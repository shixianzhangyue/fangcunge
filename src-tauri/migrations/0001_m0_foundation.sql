-- ============================================================================
-- 方寸阁 M0 底座迁移
--
-- 需求依据：
--   SRS V0.5.24 4.1 / 4.3 / NFR-12 / AC-47 / AC-51 / AC-69
--   字段级数据字典 V1.0（三册）
--   技术选型说明 V1.0 §5
--
-- 迁移范围（Q-E4 已确认）：仅 6 个底座表
--   E01 用户、E09 阶段变更、E10 操作时间线、E13 合并记录、
--   E16 导出记录（+状态事件子表）、E29 删除墓碑
--   + app_meta（schema_version / min_client_version）
--
-- 约束：
--   1. 全部业务主键 = UUIDv7（BLOB），禁止 INTEGER PRIMARY KEY AUTOINCREMENT
--   2. 排序键 = (hlc, machine_id, seq)，复合索引
--   3. E09/E10/E13/E16 只追加：DB 层触发器禁止 UPDATE/DELETE
--   4. 仅两个系统脱敏流程可经 sanitize_session 通道改写白名单列
--   5. E22~E26 按 D6 不建表
-- ============================================================================

-- ----------------------------------------------------------------------------
-- 0. app_meta：模式版本与最低兼容客户端版本
-- 依据：2.2「数据库模式版本与最低兼容客户端版本须校验，新版已迁移数据后
--       旧版客户端拒绝打开并提示升级，不得降级打开」
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS app_meta (
    id                    INTEGER PRIMARY KEY CHECK (id = 1),
    schema_version        INTEGER NOT NULL,
    min_client_version    TEXT    NOT NULL,
    migrated_at           INTEGER NOT NULL,  -- UTC 毫秒
    migration_name        TEXT    NOT NULL
) STRICT;

-- ----------------------------------------------------------------------------
-- 1. E01 用户（本机偏好）
-- 依据：4.1 E01；不参与同步、不纳入备份；无登录/权限/启动口令（NFR-09）
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e01_user (
    id                      BLOB PRIMARY KEY CHECK (length(id) = 16),  -- UUIDv7
    display_name            TEXT    NOT NULL,
    machine_id              BLOB NOT NULL UNIQUE CHECK (length(machine_id) = 16),
    timezone                TEXT    NOT NULL,               -- IANA 时区名
    desensitize_display     INTEGER NOT NULL DEFAULT 0      -- NFR-10，默认关
                            CHECK (desensitize_display IN (0, 1)),
    list_columns            TEXT    NOT NULL DEFAULT '[]',  -- JSON
    list_sort               TEXT    NOT NULL DEFAULT '{"field":"updated_at","dir":"desc"}',
    page_size               INTEGER NOT NULL DEFAULT 20
                            CHECK (page_size IN (20, 50, 100)),
    shortcuts               TEXT    NOT NULL DEFAULT '{}',  -- FR-055 P1
    export_dir              TEXT    NOT NULL,
    backup_dir              TEXT,                           -- FR-052 P1
    log_dir                 TEXT    NOT NULL,               -- NFR-26，数据目录之外
    rollback_dir            TEXT    NOT NULL,               -- 2.2，安装目录外
    sync_dir                TEXT,                           -- FR-056 P1
    cloud_dirs_marked       TEXT    NOT NULL DEFAULT '[]',  -- JSON 数组
    log_enabled             INTEGER NOT NULL DEFAULT 1      -- NFR-30
                            CHECK (log_enabled IN (0, 1)),
    auto_purge_recycle_bin  INTEGER NOT NULL DEFAULT 0      -- 2.3 第 9 条，默认关
                            CHECK (auto_purge_recycle_bin IN (0, 1)),
    hlc                     BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id_w            BLOB NOT NULL CHECK (length(machine_id_w) = 16),  -- 排序键第二段
    seq                     INTEGER NOT NULL,
    created_at              INTEGER NOT NULL,
    updated_at              INTEGER NOT NULL,
    created_by_id           BLOB NOT NULL CHECK (length(created_by_id) = 16),
    created_by_name         TEXT    NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e01_sort ON e01_user (hlc, machine_id_w, seq);

-- ----------------------------------------------------------------------------
-- 2. E09 阶段变更记录 [APPEND-ONLY]
-- 依据：4.1 E09「只增不改」；撤销以新事件实现
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e09_stage_change (
    id                          BLOB PRIMARY KEY CHECK (length(id) = 16),
    application_id              BLOB NOT NULL CHECK (length(application_id) = 16),
    event_type                  TEXT    NOT NULL
                                CHECK (event_type IN ('advance','jump','rollback',
                                                      'terminate','revive','transfer','undo')),
    from_stage_id               BLOB,
    from_stage_name_snapshot    TEXT,
    to_stage_id                 BLOB NOT NULL CHECK (length(to_stage_id) = 16),
    to_stage_name_snapshot      TEXT    NOT NULL,
    template_version            INTEGER NOT NULL,
    occurred_at                 INTEGER NOT NULL,           -- 不可变
    operator_id                 BLOB NOT NULL CHECK (length(operator_id) = 16),  -- Q-D5
    operator_name               TEXT    NOT NULL,           -- Q-D5 显示名快照
    reason                      TEXT,
    note                        TEXT,
    from_job_id                 BLOB,
    to_job_id                   BLOB,
    transfer_chain_node_id      BLOB,
    undo_of_event_id            BLOB,
    hlc                         BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id                  BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                         INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e09_sort          ON e09_stage_change (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e09_application   ON e09_stage_change (application_id, occurred_at);
CREATE INDEX IF NOT EXISTS idx_e09_event_type    ON e09_stage_change (application_id, event_type);

-- ----------------------------------------------------------------------------
-- 3. E10 操作时间线（审计）[APPEND-ONLY]
-- 依据：4.1 E10「只增不改不可删，例外仅彻底删除级联脱敏与备注作废脱敏两项」
--       NFR-12、AC-47、4.3 第 4 条
--       Q-D9：系统级运行事件不进本表，写 logpipe
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e10_timeline (
    id              BLOB PRIMARY KEY CHECK (length(id) = 16),
    occurred_at     INTEGER NOT NULL,                    -- 不可变
    operator_id     BLOB NOT NULL CHECK (length(operator_id) = 16),  -- Q-D5
    operator_name   TEXT    NOT NULL,                    -- Q-D5 显示名快照
    event_type      TEXT    NOT NULL,                    -- 仅限 FR-043 目录内 58 个类型
    object_type     TEXT    NOT NULL
                    CHECK (object_type IN (
                        'talent','version','original','job','application','note','tag',
                        'template','export','import_task','pending_item','merge_record',
                        'sanitize','email_sync','browser_capture','sync','backup','system'
                    )),
    object_id       BLOB,
    before_value    TEXT,                                -- JSON，[PII] 可脱敏
    after_value     TEXT,                                -- JSON，[PII] 可脱敏
    note            TEXT,
    desensitized    INTEGER NOT NULL DEFAULT 0
                    CHECK (desensitized IN (0, 1)),
    sanitize_kind   TEXT    NOT NULL DEFAULT 'none'
                    CHECK (sanitize_kind IN ('none','cascade_delete','note_void')),
    hlc             BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id      BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq             INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e10_sort        ON e10_timeline (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e10_object      ON e10_timeline (object_type, object_id, occurred_at);
CREATE INDEX IF NOT EXISTS idx_e10_event_type  ON e10_timeline (event_type, occurred_at);

-- ----------------------------------------------------------------------------
-- 4. E13 合并记录 [APPEND-ONLY]
-- 依据：4.1 E13「不可删除」；P0 必须按可撤销设计
--       Q-D6：撤销状态四列可被 P1 撤销流程改写，须同步追加 merge_undone 事件
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e13_merge_record (
    id                          BLOB PRIMARY KEY CHECK (length(id) = 16),
    merged_at                   INTEGER NOT NULL,         -- 不可变
    operator_id                 BLOB NOT NULL CHECK (length(operator_id) = 16),
    operator_name               TEXT    NOT NULL,
    primary_talent_id           BLOB NOT NULL CHECK (length(primary_talent_id) = 16),
    merged_talent_id            BLOB NOT NULL CHECK (length(merged_talent_id) = 16),
    field_mapping               TEXT    NOT NULL,         -- JSON 字段对照
    migration_manifest          TEXT    NOT NULL,         -- JSON 数据迁移清单
    merge_period_started_at     INTEGER NOT NULL,
    -- Q-D6：以下四列允许被 P1 撤销流程改写（状态标记，非内容改写）
    undo_status                 TEXT    NOT NULL DEFAULT 'not_undone'
                                CHECK (undo_status IN ('not_undone','undone')),
    undone_at                   INTEGER,
    undone_by_id                BLOB,
    undone_by_name              TEXT,
    hlc                         BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id                  BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                         INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e13_sort            ON e13_merge_record (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e13_primary_talent  ON e13_merge_record (primary_talent_id);
CREATE INDEX IF NOT EXISTS idx_e13_merged_talent   ON e13_merge_record (merged_talent_id);

-- ----------------------------------------------------------------------------
-- 5. E16 导出记录 [APPEND-ONLY] + 状态事件子表 [APPEND-ONLY]
-- 依据：4.1 E16「永久保存、不可删除；状态以追加事件表达，记录本身只增不改」
--       AC-43、NFR-33
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e16_export_record (
    id                      BLOB PRIMARY KEY CHECK (length(id) = 16),
    export_type             TEXT    NOT NULL
                            CHECK (export_type IN ('word','original','excel')),
    scope                   TEXT    NOT NULL,
    scope_kind              TEXT    NOT NULL
                            CHECK (scope_kind IN ('filtered_all','selected','all','recycle_bin')),
    field_list              TEXT    NOT NULL,            -- JSON 有序数组
    started_at              INTEGER NOT NULL,            -- 不可变
    operator_id             BLOB NOT NULL CHECK (length(operator_id) = 16),
    operator_name           TEXT    NOT NULL,
    file_path               TEXT    NOT NULL,
    row_count               INTEGER NOT NULL CHECK (row_count >= 0),
    export_mode             TEXT    NOT NULL
                            CHECK (export_mode IN ('normal','informed')),
    informed_reason         TEXT,                        -- 知情导出必填（AC-48）
    target_dir_snapshot     TEXT    NOT NULL,            -- 规范化真实路径快照
    template_id             BLOB,
    hlc                     BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id              BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                     INTEGER NOT NULL,
    -- 知情导出必须留痕
    CHECK (export_mode = 'normal' OR (informed_reason IS NOT NULL
                                      AND length(trim(informed_reason)) > 0))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e16_sort        ON e16_export_record (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e16_started_at  ON e16_export_record (started_at DESC);
CREATE INDEX IF NOT EXISTS idx_e16_type        ON e16_export_record (export_type);

CREATE TABLE IF NOT EXISTS e16_export_status_event (
    id                  BLOB PRIMARY KEY CHECK (length(id) = 16),
    export_id           BLOB NOT NULL CHECK (length(export_id) = 16),
    status              TEXT    NOT NULL
                        CHECK (status IN ('running','succeeded','partially_succeeded',
                                          'failed','cancelled')),
    succeeded_count     INTEGER NOT NULL CHECK (succeeded_count >= 0),
    failed_count        INTEGER NOT NULL CHECK (failed_count >= 0),
    failure_list        TEXT,                            -- JSON
    occurred_at         INTEGER NOT NULL,
    hlc                 BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id          BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                 INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e16_event_sort  ON e16_export_status_event (hlc, machine_id, seq);
CREATE INDEX IF NOT EXISTS idx_e16_event_export ON e16_export_status_event (export_id, occurred_at);

-- ----------------------------------------------------------------------------
-- 6. E29 删除墓碑
-- 依据：4.1 E29「不含任何个人信息；注册表独立于业务快照保存，纳入备份与同步，
--       长期保留」；FR-053⑥；AC-69
-- ----------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS e29_tombstone (
    id                  BLOB PRIMARY KEY CHECK (length(id) = 16),
    original_talent_id  BLOB NOT NULL UNIQUE CHECK (length(original_talent_id) = 16),  -- 原人才全局 UUID
    anonymous_label     TEXT    NOT NULL,                -- 随机匿名标识，不可反推原身份
    deleted_at          INTEGER NOT NULL,
    source_machine_id   BLOB NOT NULL CHECK (length(source_machine_id) = 16),
    hlc                 BLOB NOT NULL CHECK (length(hlc) = 8),
    machine_id          BLOB NOT NULL CHECK (length(machine_id) = 16),
    seq                 INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS idx_e29_sort ON e29_tombstone (hlc, machine_id, seq);

-- ============================================================================
-- 只追加约束：DB 层触发器
-- 依据：NFR-12③「已写入的时间线条目在本地数据库中无 UPDATE/DELETE 权限路径」、
--       AC-47①「对时间线表与导出记录表尝试 UPDATE/DELETE（应用层与数据库层各一次）
--       均被拒绝」
--
-- 脱敏豁免（唯一）：sanitize_session 会话标记
--   - 未置位 → 一律 RAISE(ABORT)
--   - 置位后 → 仅允许改写白名单列，其余列仍不可改
--   - 改写事务内必须追加对应脱敏事件，否则由应用层回滚
-- ============================================================================

-- 脱敏会话标记（单行，普通表）
--
-- 为何不用 TEMP TABLE：TEMP 表是连接级生命周期，触发器在新连接上会因
-- "no such table" 失败，导致非脱敏路径的 UPDATE 报错信息不可控。
-- 用普通表 + 单行约束，保证任何连接上语义一致。
--
-- 安全约束：
--   1. 默认 enabled=0，任何连接默认拒绝 UPDATE
--   2. enabled=1 时 kind 必填
--   3. 应用层必须在同一事务内：置位 → 改写 → 追加事件 → 复位 → COMMIT
--   4. 提供 fangcunge-audit-check 校验会话标记未被遗留为 enabled=1
CREATE TABLE IF NOT EXISTS sanitize_session (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    enabled     INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    kind        TEXT    CHECK (kind IN ('cascade_delete', 'note_void')),
    started_at  INTEGER NOT NULL DEFAULT 0,
    -- enabled=1 时 kind 必填
    CHECK (enabled = 0 OR kind IS NOT NULL)
) STRICT;

INSERT OR IGNORE INTO sanitize_session (id, enabled, kind, started_at)
VALUES (1, 0, NULL, 0);

-- 防止会话标记被删除（否则触发器会因表缺失而报错）
CREATE TRIGGER IF NOT EXISTS trg_sanitize_session_no_delete
BEFORE DELETE ON sanitize_session
BEGIN
    SELECT RAISE(ABORT, 'sanitize_session row cannot be deleted');
END;

-- ----------------------------------------------------------------------------
-- E09：完全禁止 UPDATE/DELETE（无脱敏豁免）
-- 依据：4.1 E09「只增不改」，无脱敏例外
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_e09_no_update
BEFORE UPDATE ON e09_stage_change
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e09_stage_change UPDATE forbidden');
END;

CREATE TRIGGER IF NOT EXISTS trg_e09_no_delete
BEFORE DELETE ON e09_stage_change
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e09_stage_change DELETE forbidden');
END;

-- ----------------------------------------------------------------------------
-- E10：禁止 UPDATE/DELETE，脱敏豁免仅限白名单列
-- 白名单：before_value / after_value / note / desensitized / sanitize_kind
-- 永不可改：occurred_at / operator_id / operator_name / event_type /
--           object_type / object_id / hlc / machine_id / seq / id
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_e10_update_guard
BEFORE UPDATE ON e10_timeline
BEGIN
    SELECT CASE
        -- 1) 未置位脱敏会话 → 一律拒绝
        WHEN (SELECT enabled FROM sanitize_session WHERE id = 1) IS NULL
          OR (SELECT enabled FROM sanitize_session WHERE id = 1) = 0
        THEN RAISE(ABORT, 'append-only table: e10_timeline UPDATE forbidden')

        -- 2) 脱敏类型必须合法且与会话一致
        --    OLD.sanitize_kind 为 'none' 表示首次脱敏；已脱敏行不允许二次改写
        WHEN NEW.sanitize_kind NOT IN ('cascade_delete', 'note_void')
          OR NEW.sanitize_kind != (SELECT kind FROM sanitize_session WHERE id = 1)
          OR OLD.sanitize_kind != 'none'
        THEN RAISE(ABORT, 'sanitize: sanitize_kind mismatch')

        -- 3) 永不可改列：任一变化即拒绝
        WHEN NEW.id            != OLD.id
          OR NEW.occurred_at   != OLD.occurred_at
          OR NEW.operator_id   != OLD.operator_id
          OR NEW.operator_name != OLD.operator_name
          OR NEW.event_type    != OLD.event_type
          OR NEW.object_type   != OLD.object_type
          OR NEW.hlc           != OLD.hlc
          OR NEW.machine_id    != OLD.machine_id
          OR NEW.seq           != OLD.seq
        THEN RAISE(ABORT, 'sanitize: immutable column modification forbidden')

        -- 4) object_id 仅允许在 cascade_delete 时置 NULL（脱敏后不指向实体）
        WHEN NEW.object_id IS NOT OLD.object_id
         AND (SELECT kind FROM sanitize_session WHERE id = 1) != 'cascade_delete'
        THEN RAISE(ABORT, 'sanitize: object_id only nullable in cascade_delete')

        -- 5) 脱敏标记必须置位
        WHEN NEW.desensitized != 1
        THEN RAISE(ABORT, 'sanitize: desensitized flag must be set')

        ELSE NULL
    END;
END;

CREATE TRIGGER IF NOT EXISTS trg_e10_no_delete
BEFORE DELETE ON e10_timeline
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e10_timeline DELETE forbidden');
END;

-- ----------------------------------------------------------------------------
-- E13：禁止 UPDATE/DELETE，撤销状态四列例外（Q-D6）
-- 例外列：undo_status / undone_at / undone_by_id / undone_by_name
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_e13_update_guard
BEFORE UPDATE ON e13_merge_record
BEGIN
    SELECT CASE
        -- 永不可改列
        WHEN NEW.id                      != OLD.id
          OR NEW.merged_at               != OLD.merged_at
          OR NEW.operator_id             != OLD.operator_id
          OR NEW.operator_name           != OLD.operator_name
          OR NEW.primary_talent_id       != OLD.primary_talent_id
          OR NEW.merged_talent_id        != OLD.merged_talent_id
          OR NEW.field_mapping           != OLD.field_mapping
          OR NEW.migration_manifest      != OLD.migration_manifest
          OR NEW.merge_period_started_at != OLD.merge_period_started_at
          OR NEW.hlc                     != OLD.hlc
          OR NEW.machine_id              != OLD.machine_id
          OR NEW.seq                     != OLD.seq
        THEN RAISE(ABORT, 'append-only table: e13_merge_record immutable column modification')

        -- 撤销状态只能从 not_undone → undone，不可逆
        WHEN OLD.undo_status = 'undone' AND NEW.undo_status != 'undone'
        THEN RAISE(ABORT, 'e13: undo_status cannot revert from undone')

        -- 置为 undone 时必须填撤销人与时间
        WHEN NEW.undo_status = 'undone'
         AND (NEW.undone_at IS NULL OR NEW.undone_by_id IS NULL
              OR NEW.undone_by_name IS NULL OR length(trim(NEW.undone_by_name)) = 0)
        THEN RAISE(ABORT, 'e13: undone requires undone_at and undone_by')

        ELSE NULL
    END;
END;

CREATE TRIGGER IF NOT EXISTS trg_e13_no_delete
BEFORE DELETE ON e13_merge_record
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e13_merge_record DELETE forbidden');
END;

-- ----------------------------------------------------------------------------
-- E16 导出记录 + 状态事件：完全禁止 UPDATE/DELETE
-- 依据：4.1 E16「记录本身只增不改」；AC-43「该记录无法删除」
-- ----------------------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_e16_no_update
BEFORE UPDATE ON e16_export_record
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e16_export_record UPDATE forbidden');
END;

CREATE TRIGGER IF NOT EXISTS trg_e16_no_delete
BEFORE DELETE ON e16_export_record
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e16_export_record DELETE forbidden');
END;

CREATE TRIGGER IF NOT EXISTS trg_e16_event_no_update
BEFORE UPDATE ON e16_export_status_event
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e16_export_status_event UPDATE forbidden');
END;

CREATE TRIGGER IF NOT EXISTS trg_e16_event_no_delete
BEFORE DELETE ON e16_export_status_event
BEGIN
    SELECT RAISE(ABORT, 'append-only table: e16_export_status_event DELETE forbidden');
END;

-- ============================================================================
-- E10 event_type 枚举校验（FR-043 目录内 58 个类型）
-- 依据：FR-043「凡其他条款要求留痕的操作均须在此目录内，不得另设目录外事件类型」
--       Q-D9：系统级运行事件不进本表
-- ============================================================================
CREATE TABLE IF NOT EXISTS e10_event_type_catalog (
    event_type  TEXT PRIMARY KEY,
    category    TEXT NOT NULL,
    priority    TEXT NOT NULL CHECK (priority IN ('P0', 'P1'))
) STRICT;

INSERT OR IGNORE INTO e10_event_type_catalog (event_type, category, priority) VALUES
-- 导入（6）
('import_started',              'import',    'P0'),
('import_item_succeeded',       'import',    'P0'),
('import_item_failed',          'import',    'P0'),
('import_item_duplicate',       'import',    'P0'),
('import_item_pending',         'import',    'P0'),
('import_confirmed',            'import',    'P0'),
-- 人才与版本（6）
('talent_created',              'talent',    'P0'),
('talent_field_corrected',      'talent',    'P0'),
('talent_master_field_edited',  'talent',    'P0'),
('version_uploaded',            'talent',    'P0'),
('version_set_current',         'talent',    'P0'),
('version_lock_released',       'talent',    'P0'),
-- 去重合并（8）
('dedup_pending_created',       'dedup',     'P0'),
('dedup_resolved_merged',       'dedup',     'P0'),
('dedup_resolved_created_new',  'dedup',     'P0'),
('dedup_resolved_ignored',      'dedup',     'P0'),
('dedup_resolved_expired',      'dedup',     'P0'),
('dedup_resolved_kept_dual',    'dedup',     'P0'),
('merge_executed',              'dedup',     'P0'),
('merge_undone',                'dedup',     'P1'),
-- 职位（4）
('job_created',                 'job',       'P0'),
('job_edited',                  'job',       'P0'),
('job_status_changed',          'job',       'P0'),
('job_deleted',                 'job',       'P0'),
-- 投递与阶段（8）
('application_created',         'application', 'P0'),
('stage_advanced',              'application', 'P0'),
('stage_jumped',                'application', 'P0'),
('stage_rolled_back',           'application', 'P0'),
('application_terminated',      'application', 'P0'),
('application_revived',         'application', 'P0'),
('application_transferred',     'application', 'P1'),
('stage_undo',                  'application', 'P0'),
-- 备注（3）
('note_created',                'note',      'P0'),
('note_edited',                 'note',      'P0'),
('note_voided',                 'note',      'P0'),
-- 标签（5，P1）
('tag_created',                 'tag',       'P1'),
('tag_renamed',                 'tag',       'P1'),
('tag_deleted',                 'tag',       'P1'),
('talent_tag_added',            'tag',       'P1'),
('talent_tag_removed',          'tag',       'P1'),
-- 面试场次（3，P1）
('interview_created',           'interview', 'P1'),
('interview_edited',            'interview', 'P1'),
('interview_deleted',           'interview', 'P1'),
-- 筛选方案（2，P1）
('filter_scheme_saved',         'filter',    'P1'),
('filter_scheme_deleted',       'filter',    'P1'),
-- 导出（2）
('export_executed',             'export',    'P0'),
('original_downloaded',         'export',    'P0'),
-- 邮箱与插件（3，P1）
('email_auth_changed',          'email',     'P1'),
('plugin_paired',               'plugin',    'P1'),
('plugin_unpaired',             'plugin',    'P1'),
-- 同步（2，P1）
('sync_conflict_resolved',      'sync',      'P1'),
('sync_executed',               'sync',      'P1'),
-- 删除（2）
('talent_soft_deleted',         'delete',    'P0'),
('talent_restored',             'delete',    'P0'),
-- 脱敏（2，自身不可删除）
('sanitize_cascade_delete',     'sanitize',  'P0'),
('sanitize_note_void',          'sanitize',  'P0'),
-- 备份（2，P1）
('backup_executed',             'backup',    'P1'),
('backup_restored',             'backup',    'P1');

-- E10 event_type 必须在目录内
CREATE TRIGGER IF NOT EXISTS trg_e10_event_type_check
BEFORE INSERT ON e10_timeline
WHEN NEW.event_type NOT IN (SELECT event_type FROM e10_event_type_catalog)
BEGIN
    SELECT RAISE(ABORT, 'e10: event_type not in FR-043 catalog');
END;

-- ============================================================================
-- 迁移版本记录
-- ============================================================================
INSERT INTO app_meta (id, schema_version, min_client_version, migrated_at, migration_name)
VALUES (1, 1, '0.1.0', 0, '0001_m0_foundation')
ON CONFLICT(id) DO UPDATE SET
    schema_version     = excluded.schema_version,
    min_client_version = excluded.min_client_version,
    migration_name     = excluded.migration_name;
