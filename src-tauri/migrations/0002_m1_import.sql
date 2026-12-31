-- ============================================================================
-- 方寸阁 M1 导入与本地解析迁移
--
-- 需求依据：
--   SRS V0.5.24 FR-005 ~ FR-011（P0，7 项）
--   4.1 E02/E03/E04/E05/E27/E28；4.3 第 1/2/8/12 条
--   字段级数据字典 V1.0（三册）；NFR-37 文案表 V1.0；技术选型说明 V1.0 §5
--
-- 迁移范围：
--   E02 人才（+ talent_phone / talent_email 子表）
--   E03 简历版本、E04 简历原件附件、E05 标准简历结构化内容
--   E27 导入任务（+ import_item_result 子表）、E28 待处理事项
--   resume_fts 全文检索虚表（FTS5 trigram）
--
-- 约束：
--   1. 全部业务主键 = UUIDv7（BLOB），禁止 INTEGER PRIMARY KEY AUTOINCREMENT
--   2. 排序键 = (hlc, machine_id, seq)，复合索引
--   3. E03 内容字段写入后禁止修改，仅 3 列可变
--   4. E04 原件只读，UPDATE/DELETE 全拒（脱敏豁免除外）
--   5. E02 派生列 derived_* 为可重建投影，不作权威来源
--   6. 空值不参与判重；手机号与邮箱均缺失 → dedup_limited=1
--   7. 解析失败不落库（FR-010）：无 E02/E03/E04/E05 记录
-- ============================================================================

-- ----------------------------------------------------------------------------
-- 1. E02 人才（候选人主档）
-- 依据：4.1 E02；业务主实体中唯一可删者（软删除→回收站→彻底删除=级联脱敏）
-- 关系：1:N 简历版本（E03）、1:N 投递（E07）、1:N 备注（E12）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e02_talent (
    id                          BLOB PRIMARY KEY CHECK (length(id) = 16),

    -- 主档权威字段
    name                        TEXT,                       -- [PII] 允许为空（解析不出时留空不编造，FR-007②）
    gender                      TEXT    NOT NULL DEFAULT 'unknown'
                                CHECK (gender IN ('male','female','unknown')),
    birth_date                  INTEGER,                    -- 日零点 UTC 毫秒；不得晚于当前日期
    job_status                  TEXT    NOT NULL DEFAULT 'unknown'
                                CHECK (job_status IN ('active','watching','not_considering','unknown')),
    expect_city                 TEXT,
    expect_salary_min           INTEGER CHECK (expect_salary_min IS NULL OR expect_salary_min >= 0),
    expect_salary_max           INTEGER CHECK (expect_salary_max IS NULL OR expect_salary_max >= 0),
    expect_salary_negotiable    INTEGER NOT NULL DEFAULT 0
                                CHECK (expect_salary_negotiable IN (0, 1)),
    available_date              INTEGER,

    -- 来源（0.5 来源渠道枚举）
    first_source                TEXT    NOT NULL
                                CHECK (first_source IN ('manual_import','manual_entry',
                                       'email_sync','browser_plugin','internal_correction')),
    first_source_at             INTEGER NOT NULL,
    latest_source               TEXT    NOT NULL
                                CHECK (latest_source IN ('manual_import','manual_entry',
                                       'email_sync','browser_plugin','internal_correction')),
    latest_source_at            INTEGER NOT NULL,
    source_note                 TEXT,

    -- 当前版本指针与锁定
    current_version_id          BLOB CHECK (current_version_id IS NULL
                                            OR length(current_version_id) = 16),
    current_version_locked      INTEGER NOT NULL DEFAULT 0
                                CHECK (current_version_locked IN (0, 1)),

    -- 判重辅助
    dedup_fingerprint           TEXT,                       -- 仅索引加速，不作判重依据
    dedup_limited               INTEGER NOT NULL DEFAULT 0  -- 手机号与邮箱均缺失
                                CHECK (dedup_limited IN (0, 1)),

    -- 生命周期
    deleted_at                  INTEGER,                    -- 非空即在回收站（保留 90 天）
    merged_into_id              BLOB CHECK (merged_into_id IS NULL
                                            OR length(merged_into_id) = 16),
    desensitized                INTEGER NOT NULL DEFAULT 0
                                CHECK (desensitized IN (0, 1)),

    -- 派生投影列（FR-021：可重建投影，不作权威来源）
    derived_city                TEXT,
    derived_degree              TEXT CHECK (derived_degree IS NULL OR derived_degree IN (
                                    'unknown','below_high_school','high_school',
                                    'associate','bachelor','master','phd')),
    derived_school              TEXT,
    derived_major               TEXT,
    derived_company             TEXT,
    derived_title               TEXT,
    derived_first_work_ym       TEXT,                       -- YYYY-MM，工作年限权威来源

    -- 排序键
    hlc                         BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id                  BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                         INTEGER NOT NULL,

    created_at                  INTEGER NOT NULL,
    updated_at                  INTEGER NOT NULL,

    -- 薪资区间校验（4.3 第 12 条：下限不得大于上限）
    CHECK (expect_salary_min IS NULL OR expect_salary_max IS NULL
           OR expect_salary_min <= expect_salary_max),
    -- 面议时上下限为空
    CHECK (expect_salary_negotiable = 0
           OR (expect_salary_min IS NULL AND expect_salary_max IS NULL))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e02_sort        ON e02_talent (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e02_updated     ON e02_talent (updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_e02_deleted     ON e02_talent (deleted_at)
    WHERE deleted_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_e02_merged      ON e02_talent (merged_into_id)
    WHERE merged_into_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_e02_fingerprint ON e02_talent (dedup_fingerprint)
    WHERE dedup_fingerprint IS NOT NULL AND deleted_at IS NULL AND merged_into_id IS NULL;
CREATE INDEX IF NOT EXISTS idx_e02_dedup_limited ON e02_talent (dedup_limited)
    WHERE dedup_limited = 1 AND deleted_at IS NULL;

-- ----------------------------------------------------------------------------
-- 1.1 E02 子表：talent_phone（手机号多值）
-- 依据：4.1 E02；0.7 归一化规则（FR-024、AC-36）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS talent_phone (
    id                  BLOB PRIMARY KEY CHECK (length(id) = 16),
    talent_id           BLOB NOT NULL CHECK (length(talent_id) = 16),
    raw_value           TEXT    NOT NULL,                   -- [PII] 保留用户输入原样
    normalized_value    TEXT    NOT NULL,                   -- [PII] 判重用
    is_primary          INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    kind                TEXT    NOT NULL
                        CHECK (kind IN ('mobile','landline','other')),
    extension           TEXT,                               -- 分机号（固话），不参与归一化比较
    source_version_id   BLOB CHECK (source_version_id IS NULL
                                    OR length(source_version_id) = 16),
    created_at          INTEGER NOT NULL,
    FOREIGN KEY (talent_id) REFERENCES e02_talent (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_phone_talent     ON talent_phone (talent_id);
CREATE INDEX IF NOT EXISTS idx_phone_normalized ON talent_phone (normalized_value);
-- 同一人才至多一个主号码
CREATE UNIQUE INDEX IF NOT EXISTS uq_phone_primary ON talent_phone (talent_id)
    WHERE is_primary = 1;

-- ----------------------------------------------------------------------------
-- 1.2 E02 子表：talent_email（邮箱多值）
-- 依据：4.1 E02；归一化忽略大小写、不做加号别名归一化（4.3 第 1 条）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS talent_email (
    id                  BLOB PRIMARY KEY CHECK (length(id) = 16),
    talent_id           BLOB NOT NULL CHECK (length(talent_id) = 16),
    raw_value           TEXT    NOT NULL,                   -- [PII]
    normalized_value    TEXT    NOT NULL,                   -- [PII] 判重用
    is_primary          INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    source_version_id   BLOB CHECK (source_version_id IS NULL
                                    OR length(source_version_id) = 16),
    created_at          INTEGER NOT NULL,
    FOREIGN KEY (talent_id) REFERENCES e02_talent (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_email_talent     ON talent_email (talent_id);
CREATE INDEX IF NOT EXISTS idx_email_normalized ON talent_email (normalized_value);
CREATE UNIQUE INDEX IF NOT EXISTS uq_email_primary ON talent_email (talent_id)
    WHERE is_primary = 1;

-- ----------------------------------------------------------------------------
-- 2. E03 简历版本
-- 依据：4.1 E03；新增不覆盖（4.3 第 2 条）
-- 关系：N:1 人才（E02）、1:1 原件（E04）、1:1 结构化内容（E05）
-- 不可覆盖：内容字段写入后禁止修改，仅 3 列可变
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e03_resume_version (
    id              BLOB PRIMARY KEY CHECK (length(id) = 16),
    talent_id       BLOB NOT NULL CHECK (length(talent_id) = 16),
    version_no      INTEGER NOT NULL CHECK (version_no >= 1),  -- 不可变展示序号，合并后不重编号
    source          TEXT    NOT NULL
                    CHECK (source IN ('candidate_resubmit','hr_entry','manual_import',
                           'email_sync','browser_plugin','dual_source','internal_correction')),
    source_note     TEXT,
    uploaded_at     INTEGER NOT NULL,

    -- 可变列（仅此三列）
    is_current      INTEGER NOT NULL DEFAULT 0 CHECK (is_current IN (0, 1)),
    parse_status    TEXT    NOT NULL
                    CHECK (parse_status IN ('ok','incomplete','failed')),
    parse_summary   TEXT,                                   -- 不含简历正文

    desensitized    INTEGER NOT NULL DEFAULT 0 CHECK (desensitized IN (0, 1)),

    hlc             BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id      BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq             INTEGER NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,

    FOREIGN KEY (talent_id) REFERENCES e02_talent (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e03_sort       ON e03_resume_version (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e03_talent     ON e03_resume_version (talent_id, version_no);
CREATE UNIQUE INDEX IF NOT EXISTS uq_e03_version_no
    ON e03_resume_version (talent_id, version_no);
-- 同一人才至多一个当前版本
CREATE UNIQUE INDEX IF NOT EXISTS uq_e03_current ON e03_resume_version (talent_id)
    WHERE is_current = 1;

-- E03 内容保护触发器：仅允许改 is_current / parse_status / parse_summary
-- 依据：4.1 E03「内容不可覆盖；仅 is_current、parse_status、parse_summary 可变」
CREATE TRIGGER IF NOT EXISTS trg_e03_content_immutable
BEFORE UPDATE ON e03_resume_version
WHEN OLD.talent_id    != NEW.talent_id
  OR OLD.version_no   != NEW.version_no
  OR OLD.source       != NEW.source
  OR OLD.uploaded_at  != NEW.uploaded_at
  OR OLD.id           != NEW.id
  OR IFNULL(OLD.source_note, '') != IFNULL(NEW.source_note, '')
BEGIN
    SELECT RAISE(ABORT, 'e03: content fields are immutable (only is_current/parse_status/parse_summary mutable)');
END;

-- E03 禁止删除（人才删除走级联脱敏流程，此触发器阻止裸 SQL 删除）
CREATE TRIGGER IF NOT EXISTS trg_e03_no_delete
BEFORE DELETE ON e03_resume_version
WHEN (SELECT enabled FROM sanitize_session WHERE id = 1) = 0
BEGIN
    SELECT RAISE(ABORT, 'e03: deletion requires sanitize_session (cascade delete flow)');
END;

-- ----------------------------------------------------------------------------
-- 3. E04 简历原件附件
-- 依据：4.1 E04；与 E03 1:1（version_id UNIQUE）；只读本机存储（AC-26）
-- checksum 为文件级判重唯一依据（4.1 E04、FR-025、AC-35）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e04_original_file (
    id                      BLOB PRIMARY KEY CHECK (length(id) = 16),
    version_id              BLOB NOT NULL UNIQUE CHECK (length(version_id) = 16),  -- 1:1
    original_filename       TEXT    NOT NULL,
    file_type               TEXT    NOT NULL
                            CHECK (file_type IN ('pdf','doc','docx','ppt','pptx',
                                   'png','jpg','jpeg','html')),
    file_size               INTEGER NOT NULL CHECK (file_size >= 0),
    storage_key             TEXT    NOT NULL,               -- 不含 PII（实际文件名用 UUID）
    checksum                TEXT    NOT NULL,               -- SHA-256 hex，文件级判重唯一依据

    -- 双来源预留（FR-058⑨ 双哈希判重）
    attachment_hash         TEXT,
    online_hash             TEXT,

    -- 在线快照原件（P1 浏览器插件用；不保存可执行 HTML）
    snapshot_text           TEXT,
    snapshot_structured     TEXT,                           -- JSON
    snapshot_url            TEXT,                           -- [PII] 可能含姓名
    snapshot_captured_at    INTEGER,
    is_snapshot             INTEGER NOT NULL DEFAULT 0 CHECK (is_snapshot IN (0, 1)),

    read_only               INTEGER NOT NULL DEFAULT 1 CHECK (read_only = 1),  -- AC-26 恒为 1
    desensitized            INTEGER NOT NULL DEFAULT 0 CHECK (desensitized IN (0, 1)),

    hlc                     BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id              BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                     INTEGER NOT NULL,
    created_at              INTEGER NOT NULL,

    FOREIGN KEY (version_id) REFERENCES e03_resume_version (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e04_sort     ON e04_original_file (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e04_checksum ON e04_original_file (checksum);

-- E04 只读触发器：原件不可在线修改（AC-26）
CREATE TRIGGER IF NOT EXISTS trg_e04_read_only
BEFORE UPDATE ON e04_original_file
WHEN (SELECT enabled FROM sanitize_session WHERE id = 1) = 0
BEGIN
    SELECT RAISE(ABORT, 'e04: original file is read-only (AC-26)');
END;

CREATE TRIGGER IF NOT EXISTS trg_e04_no_delete
BEFORE DELETE ON e04_original_file
WHEN (SELECT enabled FROM sanitize_session WHERE id = 1) = 0
BEGIN
    SELECT RAISE(ABORT, 'e04: deletion requires sanitize_session (cascade delete flow)');
END;

-- ----------------------------------------------------------------------------
-- 4. E05 标准简历结构化内容
-- 依据：4.1 E05；随版本绑定（1:1 E03）；简历原文栏目，非产品评价功能（1.4 术语）
-- raw_text 为全文检索来源；≤5,000,000 字符（Q-D3）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e05_resume_content (
    id                  BLOB PRIMARY KEY CHECK (length(id) = 16),
    version_id          BLOB NOT NULL UNIQUE CHECK (length(version_id) = 16),  -- 1:1

    -- 八大模块（JSON；缺失字段留空，不编造）
    basic_info          TEXT    NOT NULL DEFAULT '{}',     -- 姓名/性别/出生日期/手机/邮箱/城市
    job_intent          TEXT    NOT NULL DEFAULT '{}',     -- 期望职位/城市/薪资/到岗时间/工作性质
    educations          TEXT    NOT NULL DEFAULT '[]',
    works               TEXT    NOT NULL DEFAULT '[]',
    projects            TEXT    NOT NULL DEFAULT '[]',
    skills              TEXT    NOT NULL DEFAULT '[]',
    languages           TEXT    NOT NULL DEFAULT '[]',
    summary             TEXT,

    field_source_map    TEXT    NOT NULL DEFAULT '{}',     -- 双来源逐字段标注 attachment/online
    raw_text            TEXT    NOT NULL
                        CHECK (length(raw_text) <= 5000000),
    raw_text_sha256     TEXT    NOT NULL,

    desensitized        INTEGER NOT NULL DEFAULT 0 CHECK (desensitized IN (0, 1)),

    hlc                 BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id          BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                 INTEGER NOT NULL,
    created_at          INTEGER NOT NULL,

    FOREIGN KEY (version_id) REFERENCES e03_resume_version (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e05_sort    ON e05_resume_content (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e05_raw_sha ON e05_resume_content (raw_text_sha256);

-- E05 内容不可覆盖
CREATE TRIGGER IF NOT EXISTS trg_e05_immutable
BEFORE UPDATE ON e05_resume_content
WHEN (SELECT enabled FROM sanitize_session WHERE id = 1) = 0
BEGIN
    SELECT RAISE(ABORT, 'e05: resume content is immutable (FR-009⑥ 校正生成新版本)');
END;

CREATE TRIGGER IF NOT EXISTS trg_e05_no_delete
BEFORE DELETE ON e05_resume_content
WHEN (SELECT enabled FROM sanitize_session WHERE id = 1) = 0
BEGIN
    SELECT RAISE(ABORT, 'e05: deletion requires sanitize_session (cascade delete flow)');
END;

-- ----------------------------------------------------------------------------
-- 5. 全文检索虚表 resume_fts
-- 依据：技术选型 §5.5；FR-002；AC-34
-- 范围：仅限已入库版本；解析失败未入库的简历不进入检索
-- 分词：trigram（D3）；档位 B 实测后再定是否切 jieba
-- ----------------------------------------------------------------------------
CREATE VIRTUAL TABLE IF NOT EXISTS resume_fts USING fts5(
    version_id      UNINDEXED,
    talent_id       UNINDEXED,
    structured      ,                                       -- 解析字段拼接
    raw_text        ,
    tokenize = 'trigram'
);

-- ----------------------------------------------------------------------------
-- 6. E27 导入任务
-- 依据：4.1 E27；守恒等式（AC-68）
-- 守恒：total = success + failed + duplicate + pending + cancelled + not_executed
--       （任务终结时成立；运行/中断期另含排队与解析中，由应用层校验）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e27_import_task (
    id                      BLOB PRIMARY KEY CHECK (length(id) = 16),
    import_mode             TEXT    NOT NULL
                            CHECK (import_mode IN ('single_upload','multi_select',
                                   'drag_drop','folder')),
    started_at              INTEGER NOT NULL,
    ended_at                INTEGER,

    -- 六类计数（守恒分母为 total_count）
    total_count             INTEGER NOT NULL CHECK (total_count >= 0),
    success_count           INTEGER NOT NULL DEFAULT 0 CHECK (success_count >= 0),
    failed_count            INTEGER NOT NULL DEFAULT 0 CHECK (failed_count >= 0),
    duplicate_count         INTEGER NOT NULL DEFAULT 0 CHECK (duplicate_count >= 0),
    pending_count           INTEGER NOT NULL DEFAULT 0 CHECK (pending_count >= 0),
    cancelled_count         INTEGER NOT NULL DEFAULT 0 CHECK (cancelled_count >= 0),
    not_executed_count      INTEGER NOT NULL DEFAULT 0 CHECK (not_executed_count >= 0),

    status                  TEXT    NOT NULL
                            CHECK (status IN ('running','completed','partially_succeeded',
                                   'cancelled','interrupted')),

    batch_idempotency_key   TEXT    NOT NULL,
    retry_of_task_id        BLOB CHECK (retry_of_task_id IS NULL
                                        OR length(retry_of_task_id) = 16),  -- NFR-04 重试关联原任务
    note                    TEXT,

    hlc                     BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id              BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                     INTEGER NOT NULL,
    created_by_id           BLOB NOT NULL CHECK (length(created_by_id) = 16),
    created_by_name         TEXT    NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e27_sort   ON e27_import_task (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e27_status ON e27_import_task (status, started_at DESC);
CREATE INDEX IF NOT EXISTS idx_e27_batch  ON e27_import_task (batch_idempotency_key);
CREATE INDEX IF NOT EXISTS idx_e27_retry  ON e27_import_task (retry_of_task_id)
    WHERE retry_of_task_id IS NOT NULL;

-- 守恒校验触发器：仅在任务终结时强制等式
-- 依据：AC-68「任务终结时成立；运行/中断期等式含排队与解析中条目」
CREATE TRIGGER IF NOT EXISTS trg_e27_conservation
BEFORE UPDATE ON e27_import_task
WHEN NEW.status IN ('completed','partially_succeeded','cancelled','interrupted')
 AND NEW.total_count != NEW.success_count + NEW.failed_count + NEW.duplicate_count
                        + NEW.pending_count + NEW.cancelled_count + NEW.not_executed_count
BEGIN
    SELECT RAISE(ABORT, 'e27: conservation violated (AC-68 total != success+failed+duplicate+pending+cancelled+not_executed)');
END;

-- ----------------------------------------------------------------------------
-- 6.1 E27 子表：import_item_result（逐项结果）
-- 依据：4.1 E27；条目级幂等键（FR-005⑤）
-- 解析失败不落库（FR-010）：失败项仅保留本条记录（文件名+原因）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS import_item_result (
    id                      BLOB PRIMARY KEY CHECK (length(id) = 16),
    task_id                 BLOB NOT NULL CHECK (length(task_id) = 16),
    item_seq                INTEGER NOT NULL CHECK (item_seq >= 0),
    file_name               TEXT    NOT NULL,
    file_path_snapshot      TEXT    NOT NULL,               -- 源文件移动后重试按此提示
    file_size               INTEGER NOT NULL CHECK (file_size >= 0),
    file_checksum           TEXT,                           -- 计算完成前为空

    -- 条目级幂等键 = 任务ID + 条目序号 + 文件哈希（FR-005⑤）
    item_idempotency_key    TEXT    NOT NULL,

    result                  TEXT    NOT NULL
                            CHECK (result IN ('success','failed','duplicate','pending',
                                   'cancelled','not_executed')),
    failure_stage           TEXT    CHECK (failure_stage IS NULL OR failure_stage IN (
                                'read','decompress','extract','ocr','structure',
                                'validate','store')),
    failure_code            TEXT,                           -- 映射 NFR-37 文案表键

    talent_id               BLOB CHECK (talent_id IS NULL OR length(talent_id) = 16),
    version_id              BLOB CHECK (version_id IS NULL OR length(version_id) = 16),
    pending_item_id         BLOB CHECK (pending_item_id IS NULL OR length(pending_item_id) = 16),

    retry_count             INTEGER NOT NULL DEFAULT 0 CHECK (retry_count >= 0),
    last_retry_at           INTEGER,
    processed_at            INTEGER,

    hlc                     BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id              BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                     INTEGER NOT NULL,

    FOREIGN KEY (task_id) REFERENCES e27_import_task (id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_item_task      ON import_item_result (task_id, item_seq);
CREATE UNIQUE INDEX IF NOT EXISTS uq_item_idem ON import_item_result (item_idempotency_key);
CREATE INDEX IF NOT EXISTS idx_item_result    ON import_item_result (task_id, result);
CREATE INDEX IF NOT EXISTS idx_item_checksum  ON import_item_result (file_checksum)
    WHERE file_checksum IS NOT NULL;

-- ----------------------------------------------------------------------------
-- 7. E28 待处理事项
-- 依据：4.1 E28；疑似重复等需用户裁决；未裁决前不自动新建、不自动合并
-- 保留：90 天，30 天提醒，过期删除待裁决内容并保留事项记录
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e28_pending_item (
    id                  BLOB PRIMARY KEY CHECK (length(id) = 16),
    kind                TEXT    NOT NULL
                        CHECK (kind IN ('suspected_duplicate','recycle_restore_conflict',
                               'import_review')),
    status              TEXT    NOT NULL DEFAULT 'pending'
                        CHECK (status IN ('pending','resolved','ignored','expired')),

    -- 关联对象
    talent_id           BLOB CHECK (talent_id IS NULL OR length(talent_id) = 16),
    related_talent_id   BLOB CHECK (related_talent_id IS NULL
                                    OR length(related_talent_id) = 16),
    import_item_id      BLOB CHECK (import_item_id IS NULL
                                    OR length(import_item_id) = 16),

    -- 待裁决内容（过期后清空，事项记录保留）
    payload             TEXT,                               -- JSON
    payload_expired     INTEGER NOT NULL DEFAULT 0 CHECK (payload_expired IN (0, 1)),

    created_at          INTEGER NOT NULL,
    remind_at           INTEGER,                            -- 30 天提醒
    expires_at          INTEGER,                            -- 90 天过期
    resolved_at         INTEGER,
    resolved_by_id      BLOB CHECK (resolved_by_id IS NULL
                                    OR length(resolved_by_id) = 16),
    resolved_by_name    TEXT,
    resolution          TEXT,

    hlc                 BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id          BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                 INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e28_sort   ON e28_pending_item (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e28_status ON e28_pending_item (status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_e28_expire ON e28_pending_item (expires_at)
    WHERE status = 'pending';

-- ============================================================================
-- 迁移完成标记
-- ============================================================================
UPDATE app_meta
   SET schema_version     = 2,
       min_client_version = '0.2.0',
       migrated_at        = strftime('%s','now') * 1000,
       migration_name     = '0002_m1_import'
 WHERE id = 1;
