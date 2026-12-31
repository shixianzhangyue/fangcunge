# 方寸阁 NFR-37 提示文案表 V1.0

| 项 | 内容 |
|---|---|
| 依据 | 《方寸阁软件需求说明书（SRS）V0.5.24》NFR-37、NFR-20、FR-010、FR-049、FR-053、FR-057、FR-058；架构基线 `方寸阁_阶段0_研发启动与架构基线方案_V0.3.md` |
| 性质 | **开发前冻结产物**（NFR-37 交付物） |
| 版本 | **V1.0（冻结）**｜2026-12-30 冻结，基于 V0.1 |
| 状态 | ✅ **已冻结**。本表是面向用户提示文案的**唯一来源**；实现中任何面向用户的提示必须引用键，禁止硬编码 |
| 实现载体 | `src-tauri/crates/msgcatalog/messages.toml`（唯一来源）；前端只读映射 |
| 冻结确认 | **Q-M4 已确认：P1 文案（62 条）一并冻结**；Q-M1/M2/M3/M5/M6 按推荐执行 |
| 本版新增 | 第 10.1 节「依赖自检与组件降级」13 条（对应架构基线 V0.3 §2.5） |

---

## 0. 文案规范

### 0.1 强制结构（NFR-20）

每条文案必须包含两部分，**禁止只报错误码**：

| 部分 | 要求 |
|---|---|
| **发生了什么** | 用用户能懂的话描述事实，不暴露内部术语/堆栈/错误码 |
| **可以做什么** | 给出具体可执行的下一步（改选路径 / 重试 / 补录 / 联系等） |

### 0.2 字段定义

| 字段 | 说明 |
|---|---|
| **键** | 稳定 ID，格式 `域.场景.原因`；变更须走 changelog，**不得复用已废弃键** |
| **触发条件** | 精确触发场景（含前置状态） |
| **文案** | 面向用户的完整提示 |
| **可行动建议** | 独立列出，便于 UI 分层展示（主提示 + 操作按钮） |
| **操作按钮** | 建议的按钮文案与行为（可为空） |
| **级别** | `error`（阻断）/ `warning`（需确认）/ `info`（告知）/ `success` |
| **P** | 优先级：P0 必交付 / P1 随对应功能交付 |

### 0.3 变量占位符

文案中用 `{变量名}` 标注运行时替换项。**所有变量值须经脱敏检查**（手机号/邮箱/正文不得整段拼入文案）。

| 变量 | 说明 | 示例 |
|---|---|---|
| `{file_name}` | 文件名（截断至 60 字符） | `张三_简历.pdf` |
| `{file_path}` | 路径（截断至 80 字符，中间省略） | `D:\简历\2026\张三.pdf` |
| `{count}` | 数量 | `27` |
| `{dir}` | 目录路径 | `D:\方寸阁\导出` |
| `{limit}` | 上限值 | `1GB` |
| `{field}` | 字段名（中文） | `手机号` |
| `{stage_from}` / `{stage_to}` | 阶段名 | `初筛` / `面试` |
| `{job_from}` / `{job_to}` | 职位名 | `Java 工程师` |
| `{days}` | 天数 | `90` |
| `{version}` | 版本号 | `V2` |
| `{size}` | 大小（人类可读） | `213MB` |
| `{pct}` | 百分比 | `8%` |
| `{reason}` | 原因描述（中文，不得为错误码） | `文件已损坏` |
| `{status}` | 状态名（中文） | `已关闭` |
| `{value}` | 字段值（**须脱敏后传入**） | `138****5678` |
| `{talent}` | 人才显示名（脱敏规则同列表展示） | `张三` |
| `{account}` | 邮箱账户标识（**不显示完整邮箱地址**） | `work@example.com` |
| `{folder}` | 邮箱文件夹名 | `收件箱` |
| `{site}` | 来源站点名 | `某招聘网站` |
| `{minutes}` | 分钟数 | `5` |
| `{n}` | 序号 / 次数 | `1` |
| `{window}` | 时间窗口描述 | `2026-12-01 至 2026-12-30` |

> **变量白名单为 CI 校验项**：文案中出现白名单外的 `{变量}` 即构建失败。
> **脱敏约束**：`{value}`、`{talent}`、`{account}` 传入前必须经脱敏处理；日志中不得记录这些变量的明文值。

### 0.4 禁止事项

| 禁止 | 原因 |
|---|---|
| 硬编码散落 | NFR-37 明确「实现时提示文案不得硬编码散落」 |
| 只报错误码 | NFR-20 |
| 文案中拼入简历正文、手机号、邮箱明文 | 2.3 第 13 条（脱敏）；文案会进日志与截图 |
| 文案中出现"评估/评价/评分"字样 | AC-60 |
| 出现"归档"字样 | AC-53：产品内不存在任何归档入口或字段 |
| 出现"QS 排名"字样 | DEP-05、AC-55 |
| 提示用户"联系管理员" | 单人使用，无管理员（1.3.2） |

---

## 1. 导入/解析失败九类（FR-010、P0）

> SRS FR-010 原文九类：**格式不支持 / 加密 / 损坏 / OCR 无有效文本 / 超时 / 解压超限 / 嵌套超限 / 图片像素超限 / 源文件不可用**。

| 键 | 触发条件 | 文案（发生了什么 + 可以做什么） | 操作按钮 | 级别 |
|---|---|---|---|---|
| `import.fail.unsupported_format` | 文件扩展名/实际格式不在九种支持格式内 | **发生了什么**：`{file_name}` 的格式暂不支持，方寸阁只能解析 PDF、Word（DOC/DOCX）、PPT（PPT/PPTX）、图片（PNG/JPG/JPEG）和 HTML 简历。<br>**可以做什么**：请用 Word 或 WPS 另存为 DOCX 或 PDF 后重新导入。 | 知道了 | error |
| `import.fail.encrypted` | 文件受密码保护或加密 | **发生了什么**：`{file_name}` 被加密，方寸阁无法读取其中的内容。<br>**可以做什么**：请在 Word 或 WPS 中解除密码保护后重新导入；方寸阁不会尝试破解密码。 | 知道了 | error |
| `import.fail.corrupted` | 文件结构损坏、无法解压或读取 | **发生了什么**：`{file_name}` 已损坏，无法读取内容。<br>**可以做什么**：请用 Word 或 WPS 打开该文件并另存一份，再导入新文件；若原文件已无法打开，需要向候选人重新索取。 | 知道了 | error |
| `import.fail.ocr_no_text` | 图片/扫描件 OCR 后无有效文本 | **发生了什么**：`{file_name}` 中没有识别出可用的文字，可能是图片过于模糊、倾斜或分辨率过低。<br>**可以做什么**：请提供更清晰的原图或 PDF 版本重新导入；若只有这一份，可以在导入后手工补录关键信息。 | 知道了 | error |
| `import.fail.timeout` | 解析超过硬超时（文本 60s / OCR 180s / ≥100MB 300s，取最大） | **发生了什么**：`{file_name}` 解析超时（已超过 {limit}），已中止且未保存任何数据。<br>**可以做什么**：文件可能过大或过于复杂，可以点击重试再试一次；若仍超时，建议请候选人提供更简洁的版本。 | 重试 / 知道了 | error |
| `import.fail.decompress_overflow` | 解压后总量超过 1GB | **发生了什么**：`{file_name}` 解压后大小超过 {limit} 上限，为避免占用过多磁盘空间已中止。<br>**可以做什么**：请将简历从压缩包中单独取出后导入，不要直接导入压缩包。 | 知道了 | error |
| `import.fail.nesting_overflow` | 压缩包嵌套超过 3 层 | **发生了什么**：`{file_name}` 的压缩包嵌套超过 {limit} 层，方寸阁最多支持 3 层嵌套。<br>**可以做什么**：请把简历文件单独取出后导入。 | 知道了 | error |
| `import.fail.pixel_overflow` | 图片像素超过 1 亿 | **发生了什么**：`{file_name}` 的像素量超过 {limit} 上限，处理它会占用过多内存，已中止。<br>**可以做什么**：请将图片缩小或降低分辨率后重新导入（建议长边不超过 8000 像素）。 | 知道了 | error |
| `import.fail.source_unavailable` | 源文件不存在、被占用、无读权限或已被移动 | **发生了什么**：`{file_name}` 无法读取，文件可能已被移动、删除，或正被其他程序占用。<br>**可以做什么**：请确认文件仍在原位置 `{file_path}` 并关闭占用它的程序，然后点击重试；若文件已移动，请重新选择文件导入。 | 重试 / 重新选择 | error |

### 1.1 失败清单与重试（FR-010）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `import.fail_list.summary` | 导入任务结束且存在失败项 | **发生了什么**：本次导入 {count} 份，其中 {count} 份解析失败，失败的文件未保存任何数据。<br>**可以做什么**：失败清单列出了每个文件的原因，可以逐个重试，也可以导出清单稍后处理。 | 重试全部 / 导出失败清单 | warning |
| `import.fail_list.item` | 失败清单单行 | `{file_name}` — `{reason}`（`{reason}` 取自对应失败类型的文案） | 重试 | error |
| `import.fail_list.exported` | 导出失败清单成功 | 失败清单已导出到 `{dir}`，共 {count} 条。 | 打开目录 | success |
| `import.retry.no_source` | 重试时源文件已移动 | **发生了什么**：重试失败，`{file_name}` 已不在原位置 `{file_path}`。<br>**可以做什么**：请重新选择该文件后再试。 | 重新选择 | error |

---

## 2. 导入过程与结果（FR-005/FR-010、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `import.queue.started` | 导入任务开始 | 正在导入 {count} 份简历，解析在后台进行，可以继续做其他事。 | 查看进度 | info |
| `import.queue.paused` | 用户暂停队列 | 导入已暂停，已完成的 {count} 份已保存，其余 {count} 份等待继续。 | 继续 | info |
| `import.queue.cancelled` | 用户取消任务 | **发生了什么**：导入已取消，已完成的 {count} 份已保存，{count} 份未开始（记为"未执行"）。<br>**可以做什么**：可以在导入历史中查看本次任务的结果，未执行的文件可以重新导入。 | 查看历史 | info |
| `import.queue.interrupted` | 客户端异常退出后重启发现中断任务 | **发生了什么**：上次导入被中断（客户端未正常退出），已完成的 {count} 份已保存。<br>**可以做什么**：可以从中断处继续导入，已完成的文件不会重复处理。 | 继续导入 / 放弃 | warning |
| `import.confirm.required` | 手动上传单份进入预览态 | 请核对解析结果后点击"确认入库"。关闭此窗口将丢弃解析结果，不会保存任何数据。 | 确认入库 / 取消 | info |
| `import.confirm.discarded` | 关闭预览未确认 | 已取消入库，解析结果已丢弃，人才库中没有新增记录。 | — | info |
| `import.result.conservation_mismatch` | 六类计数不守恒（内部校验失败） | **发生了什么**：本次导入的结果统计不一致（总份数与各类结果之和不等），这属于程序异常。<br>**可以做什么**：请在"设置-日志"中导出日志并反馈；本次已成功的文件不受影响。 | 打开日志目录 | error |
| `import.item.duplicate_in_batch` | 批次内同文件哈希已出现 | `{file_name}` 与本批次中已处理的文件相同，已跳过。 | 知道了 | info |
| `import.item.parse_incomplete` | 解析成功但主要字段缺失 | **发生了什么**：`{file_name}` 已入库，但部分字段未能识别（缺失：{field}），未识别项已留空。<br>**可以做什么**：可以在人才详情中手工补录；补录手机号或邮箱后会生成新的校正版本并重新参与去重。 | 去补录 / 知道了 | warning |
| `import.item.dedup_limited` | 手机号与邮箱均缺失 | **发生了什么**：`{file_name}` 已入库，但手机号和邮箱都未能识别，这条记录暂时无法参与去重。<br>**可以做什么**：该记录已进入"待补全"清单，补录手机号或邮箱后会自动重新参与去重。 | 去补录 / 知道了 | warning |
| `import.source_file_moved` | 重试时源文件路径变化 | **发生了什么**：`{file_name}` 的位置已变化，原路径 `{file_path}` 不可用。<br>**可以做什么**：请重新选择该文件后再试。 | 重新选择 | error |
| `import.mode.confirm_path_note` | 导入方式选择页 | 只有「手动上传单份」需要人工确认入库；批量多选、拖拽、文件夹导入按默认解析结果直接入库，即使只有 1 份也一样，事后可在人才详情中校正。 | — | info |
| `import.mode.single_upload_title` | 导入方式卡片标题 | 手动上传单份 | — | info |
| `import.mode.multi_select_title` | 导入方式卡片标题 | 批量多选 | — | info |
| `import.mode.drag_drop_title` | 导入方式卡片标题 | 拖拽导入 | — | info |
| `import.mode.folder_title` | 导入方式卡片标题 | 文件夹导入 | — | info |
| `import.mode.single_upload_desc` | 导入方式卡片说明 | 解析后展示结果，须点击「确认入库」才写入人才库 | — | info |
| `import.mode.multi_select_desc` | 导入方式卡片说明 | 按默认解析结果直接入库，事后可校正 | — | info |
| `import.mode.drag_drop_desc` | 导入方式卡片说明 | 按默认解析结果直接入库，事后可校正 | — | info |
| `import.mode.folder_desc` | 导入方式卡片说明 | 递归含子文件夹，不支持格式逐项列入结果 | — | info |
| `import.mode.tag_confirm` | 导入方式标签 | 须人工确认 | — | info |
| `import.mode.tag_direct` | 导入方式标签 | 直接入库 | — | info |
| `import.mode.need_confirm_notice` | 已选手动单份 | **发生了什么**：本方式需要人工确认入库。<br>**可以做什么**：解析后会展示「原文 vs 结构化字段」对照视图，须点击「确认入库」才写入人才库；关闭预览即丢弃，不留任何数据。 | — | warning |
| `import.mode.direct_notice` | 已选批量/拖拽/文件夹 | 本方式无人工确认步骤，解析完成后按默认结果直接写入人才库，事后可校正。 | — | info |
| `import.preview.incomplete_notice` | 预览判定为解析不完整 | **发生了什么**：部分字段未能识别，未识别项将留空入库。<br>**可以做什么**：请核对并补录；缺失项：{field}。 | 去补录 / 知道了 | warning |
| `import.preview.dedup_limited_notice` | 预览判定去重能力受限 | **发生了什么**：手机号与邮箱均缺失，该人才暂时无法参与去重。<br>**可以做什么**：该人才将进入「待补全」清单，补录后自动重新参与去重比对。 | 去补录 / 知道了 | warning |
| `import.preview.low_confidence_notice` | 预览含 OCR 低置信度字段 | **发生了什么**：以下内容识别置信度较低：{field}。<br>**可以做什么**：已高亮显示，请重点核对后再确认入库。 | 知道了 | info |
| `import.preview.source_unavailable_notice` | 预览时源文件不可用 | **发生了什么**：源文件已移动或删除。<br>**可以做什么**：确认入库需要读取原件，请重新选择文件。 | 重新选择 | error |
| `import.preview.unnamed_hint` | 姓名为空时的输入提示 | 留空则显示「未命名人才」 | — | info |
| `import.preview.date_hint` | 日期字段输入提示 | YYYY-MM | — | info |
| `import.preview.date_until_now_hint` | 结束日期输入提示 | 留空表示至今 | — | info |
| `import.preview.no_education` | 未识别到教育经历 | 未识别到教育经历，可点击「+ 添加」手工补录。 | — | info |
| `import.preview.no_work` | 未识别到工作经历 | 未识别到工作经历，可点击「+ 添加」手工补录。 | — | info |
| `import.preview.no_project` | 未识别到项目经历 | 未识别到项目经历。 | — | info |
| `import.preview.footer_note` | 预览操作栏说明 | 未点击「确认入库」前，人才库不会有任何新增；关闭预览即丢弃全部解析结果。 | — | info |
| `import.label.total` | 统计标签 | 总份数 | — | info |
| `import.label.success` | 统计标签 | 成功 | — | info |
| `import.label.failed` | 统计标签 | 失败 | — | info |
| `import.label.duplicate` | 统计标签 | 重复 | — | info |
| `import.label.pending` | 统计标签 | 待处理 | — | info |
| `import.label.cancelled` | 统计标签 | 取消 | — | info |
| `import.label.not_executed` | 统计标签 | 未执行 | — | info |
| `import.result.title` | 结果页标题 | 导入结果 | — | info |
| `import.result.items_title` | 结果页明细标题 | 逐文件结果 | — | info |
| `import.result.col_file` | 明细表列头 | 文件名 | — | info |
| `import.result.col_size` | 明细表列头 | 大小 | — | info |
| `import.result.col_result` | 明细表列头 | 结果 | — | info |
| `import.result.col_reason` | 明细表列头 | 失败原因 | — | info |
| `import.page.title` | 导入页标题 | 简历导入 | — | info |
| `import.page.subtitle` | 导入页副标题 | 支持九种格式：PDF / DOC / DOCX / PPT / PPTX / PNG / JPG / JPEG / HTML。全部解析与 OCR 在本机完成，不联网。 | — | info |
| `import.page.select_mode_title` | 方式选择卡片标题 | 选择导入方式 | — | info |
| `import.page.reselect` | 重新选择方式按钮 | 重新选择方式 | — | info |
| `import.page.select_single` | 选择单份按钮 | 选择 1 份简历 | — | info |
| `import.page.select_multi` | 选择多份按钮 | 选择多份简历 | — | info |
| `import.page.select_folder` | 选择文件夹按钮 | 选择文件夹 | — | info |
| `import.page.pending_files` | 待导入文件数 | 待导入 {count} 个文件 | — | info |
| `import.page.start_import` | 开始导入按钮 | 开始导入（{count} 份） | — | info |
| `import.page.importing` | 导入中 | 导入中… | — | info |
| `import.page.continue_import` | 继续导入按钮 | 继续导入 | — | info |
| `import.page.preview_discarded` | 预览已丢弃 | 预览已丢弃，未写入任何数据 | — | info |
| `import.page.preview_confirmed` | 预览已确认入库 | 已确认入库，可在人才库中查看该人才。 | 查看人才 | info |
| `import.page.more_than_200` | 文件数超 200 的提示 | 仅显示前 200 项，实际导入 {count} 项。 | — | info |
| `import.preview.title` | 预览页标题 | 简历导入 · 预览校正 | — | info |
| `import.preview.raw_pane` | 原文区标题 | 简历原文 | — | info |
| `import.preview.form_pane` | 结构化区标题 | 结构化字段（可逐项修正） | — | info |
| `import.preview.group_basic` | 字段分组 | 基本信息 | — | info |
| `import.preview.group_intent` | 字段分组 | 求职意向 | — | info |
| `import.preview.group_education` | 字段分组 | 教育经历 | — | info |
| `import.preview.group_work` | 字段分组 | 工作经历 | — | info |
| `import.preview.group_project` | 字段分组 | 项目经历 | — | info |
| `import.preview.group_summary` | 字段分组 | 个人总结 | — | info |
| `import.preview.field_name` | 字段标签 | 姓名 | — | info |
| `import.preview.field_gender` | 字段标签 | 性别 | — | info |
| `import.preview.field_age` | 字段标签 | 年龄 | — | info |
| `import.preview.field_phone` | 字段标签 | 手机号 | — | info |
| `import.preview.field_email` | 字段标签 | 邮箱 | — | info |
| `import.preview.field_city` | 字段标签 | 城市 | — | info |
| `import.preview.field_years` | 字段标签 | 工作年限 | — | info |
| `import.preview.field_expect_position` | 字段标签 | 期望职位 | — | info |
| `import.preview.field_expect_city` | 字段标签 | 期望城市 | — | info |
| `import.preview.field_salary_min` | 字段标签 | 期望薪资下限（元/月） | — | info |
| `import.preview.field_salary_max` | 字段标签 | 期望薪资上限（元/月） | — | info |
| `import.preview.field_school` | 字段标签 | 学校 | — | info |
| `import.preview.field_degree` | 字段标签 | 学历 | — | info |
| `import.preview.field_major` | 字段标签 | 专业 | — | info |
| `import.preview.field_start` | 字段标签 | 起始（YYYY-MM） | — | info |
| `import.preview.field_end` | 字段标签 | 结束（YYYY-MM） | — | info |
| `import.preview.field_company` | 字段标签 | 公司 | — | info |
| `import.preview.field_position` | 字段标签 | 职位 | — | info |
| `import.preview.field_project_name` | 字段标签 | 项目名称 | — | info |
| `import.preview.field_role` | 字段标签 | 角色 | — | info |
| `import.preview.btn_add` | 添加条目按钮 | + 添加 | — | info |
| `import.preview.btn_remove` | 删除条目按钮 | 删除 | — | info |
| `import.preview.btn_discard` | 关闭预览按钮 | 关闭预览（丢弃） | — | info |
| `import.preview.btn_confirm` | 确认入库按钮 | 确认入库 | — | info |
| `import.preview.entry_nth` | 条目序号 | 第 {count} 条 | — | info |
| `import.preview.low_conf_hint` | 低置信度字段提示 | **发生了什么**：该字段识别置信度较低。<br>**可以做什么**：请对照原文核对后再确认入库。 | — | warning |
| `import.preview.gender_male` | 性别选项 | 男 | — | info |
| `import.preview.gender_female` | 性别选项 | 女 | — | info |
| `import.preview.gender_unknown` | 性别选项 | 未知 | — | info |
| `import.degree.unknown` | 学历选项 | 未知 | — | info |
| `import.degree.below_high_school` | 学历选项 | 高中以下 | — | info |
| `import.degree.high_school` | 学历选项 | 高中 | — | info |
| `import.degree.associate` | 学历选项 | 大专 | — | info |
| `import.degree.bachelor` | 学历选项 | 本科 | — | info |
| `import.degree.master` | 学历选项 | 硕士 | — | info |
| `import.degree.phd` | 学历选项 | 博士 | — | info |

---

## 3. 去重与合并（FR-024/025/026、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `dedup.suspected.found` | 导入命中库内人才主判据 | **发生了什么**：`{file_name}` 的{field}与已有人才一致，疑似同一人。<br>**可以做什么**：方寸阁不会自动合并。请选择"合并到已有人才"（作为新版本追加）或"新建人才"（需二次确认），也可以先放入待处理清单稍后裁决。 | 合并到已有人才 / 新建人才 / 稍后处理 | warning |
| `dedup.suspected.multi_candidates` | 命中多个候选人才 | **发生了什么**：`{file_name}` 的{field}与 {count} 位已有人才一致。<br>**可以做什么**：请在候选列表中选择要合并到哪一位，或选择"新建人才"。方寸阁不会替你决定。 | 查看候选 / 新建人才 / 稍后处理 | warning |
| `dedup.secondary.hint` | 主判据未命中但姓名+最近公司均非空且一致 | **发生了什么**：`{file_name}` 的姓名和最近公司与已有人才一致，可能相关但不足以判定。<br>**可以做什么**：可以查看该人才确认是否为同一人；选择"忽略"后本次不再提示。 | 查看人才 / 忽略 | info |
| `dedup.create_new.confirm` | 用户选择"新建人才" | **发生了什么**：你将把 `{file_name}` 建成一条独立人才，与已有人才并存。<br>**可以做什么**：确认后两条记录各自独立，可分别投递；若之后发现是同一人，可以手动合并。 | 确认新建 / 返回 | warning |
| `dedup.ignore.done` | 用户选择"忽略"辅判据提示 | 已忽略本次提示，之后不会再为这个组合提示。 | 知道了 | info |
| `dedup.pending.resolved_merged` | 待处理裁决为"合并" | 已合并到目标人才，文件作为新版本追加，裁决已记入时间线。 | 查看人才 | success |
| `dedup.pending.resolved_created_new` | 待处理裁决为"新建人才" | 已新建独立人才，裁决已记入时间线。 | 查看人才 | success |
| `dedup.pending.resolved_ignored` | 待处理裁决为"忽略" | 已忽略该事项，待裁决内容已删除，来源已标记为已处理。 | 知道了 | info |
| `dedup.pending.expired` | 待处理事项 90 天到期 | **发生了什么**：{count} 条疑似重复事项已超过 {days} 天未裁决，待裁决内容已删除，事项记录保留。<br>**可以做什么**：若仍需处理，可以重新导入相关简历。 | 知道了 | info |
| `dedup.pending.reminder` | 待处理事项 30 天未裁决 | 有 {count} 条疑似重复事项已等待 {days} 天，请尽快裁决。 | 去处理 / 稍后 | info |
| `dedup.pending.kept_dual` | 裁决为"保留双主档" | 已保留两条独立人才记录，不做合并。 | 知道了 | info |
| `merge.confirm` | 用户发起合并 | **发生了什么**：你将把两位人才合并为一条，被合并记录下的投递、简历版本、备注、标签会全部迁移到保留的那一条。<br>**可以做什么**：请逐字段选择保留哪一侧的值。合并记录会保存字段对照与迁移清单，可随时查看。 | 确认合并 / 返回 | warning |
| `merge.validation.phone_mismatch` | 合并时两侧手机号不同且未做选择 | **发生了什么**：两位人才的手机号不同，尚未选择保留哪一个。<br>**可以做什么**：请选择保留哪个号码作为主号码，其余号码会作为附加号码保留（合并后不会自动合并不同手机号）。 | 选择主号码 | error |
| `merge.validation.salary_mismatch` | 合并时期望薪资区间冲突 | **发生了什么**：两位人才的期望薪资区间不一致。<br>**可以做什么**：请选择保留哪一侧的薪资区间，或改为"面议"。 | 选择薪资 / 返回 | error |
| `merge.done` | 合并完成 | 已合并为一条人才，{count} 条投递、{count} 个简历版本、{count} 条备注已迁移，合并记录可随时查看。 | 查看人才 / 查看合并记录 | success |
| `merge.same_job_duplicates_kept` | 合并后同职位存在多条投递 | **发生了什么**：合并后该职位下保留了 {count} 条投递记录（按时间线顺序，未丢弃）。<br>**可以做什么**：这属于历史遗留，方寸阁不会自动终止或删除任何投递，你可以自行决定保留哪一条继续推进。 | 知道了 | info |
| `merge.undo.not_delivered` | 用户点击"撤销合并"（P1 未交付） | 撤销合并功能尚未交付（后续版本）。当前合并记录已保存字段对照与迁移清单，可用于人工核对。 | 知道了 | info |
| `dedup.fingerprint.note` | 用户查看去重指纹说明 | 去重依据为手机号或邮箱；两者都缺失的记录不参与去重。系统不会自动合并任何人才。 | 知道了 | info |

---

## 4. 导出与路径拦截（FR-045~048/FR-010/FR-011/FR-021/FR-030/FR-050、P0）

### 4.1 路径拦截（AC-48、AC-71）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `path.data_dir.cloud_blocked` | 数据目录（或安装目录）位于云盘/同步目录 | **发生了什么**：数据目录 `{dir}` 位于云盘或同步目录中，简历等明文数据会被自动同步到云端。<br>**可以做什么**：方寸阁不允许把数据目录放在这类位置，且不提供"知情放行"。请重新选择安装位置到本地非同步目录（如 `D:\方寸阁`）。 | 重新选择位置 | error |
| `path.data_dir.cloud_blocked_install` | 安装期检测到安装位置位于云盘/同步目录 | **发生了什么**：安装位置 `{dir}` 位于云盘或同步目录中，装好后简历等明文数据会被自动同步到云端。<br>**可以做什么**：请改选本地非同步目录（如 `D:\方寸阁`）作为安装位置。 | 重新选择位置 / 取消安装 | error |
| `path.data_dir.temp_blocked` | 安装位置位于 `%TEMP%` 等易被清理位置 | **发生了什么**：安装位置 `{dir}` 是系统临时目录，可能被磁盘清理工具自动清除，数据会丢失。<br>**可以做什么**：请改选其他本地目录作为安装位置。 | 重新选择位置 / 取消安装 | error |
| `path.data_dir.no_write_permission` | 安装/数据目录无写权限 | **发生了什么**：`{dir}` 没有写入权限，方寸阁无法在其中保存数据。<br>**可以做什么**：请改选有写入权限的本地目录，或检查该目录的权限设置。 | 重新选择位置 | error |
| `path.overlap.blocked` | 五类目录中任意两个相等或互为父子（数据目录为安装目录子目录除外） | **发生了什么**：`{dir}` 与已设置的另一类目录相同或互为父子目录，这会导致数据被意外覆盖或随其他目录同步出去。<br>**可以做什么**：请选择互不包含的独立目录。 | 重新选择 | error |
| `path.export.sync_dir_blocked` | 导出/原件下载目标位于多机同步目录 | **发生了什么**：导出目标 `{dir}` 是多机同步目录，导出的明文简历会被同步到云端。<br>**可以做什么**：请改选本地非同步目录；若确实需要导出到该位置，可以勾选下方确认框走"知情导出"，该操作会永久留痕。 | 改选目录 / 我已知晓，知情导出 | warning |
| `path.export.cloud_dir_blocked` | 导出/原件下载目标位于云盘同步目录 | **发生了什么**：导出目标 `{dir}` 是云盘同步目录（如你已标记或系统检测到的同步目录），导出的明文简历会被自动上传到云端。<br>**可以做什么**：请改选本地非同步目录；若确实需要导出到该位置，可以勾选下方确认框走"知情导出"，该操作会永久留痕。 | 改选目录 / 我已知晓，知情导出 | warning |
| `path.export.informed_confirm` | 用户勾选"知情导出" | **发生了什么**：你将把明文导出件写入 `{dir}`，该文件可能离开本机并被上传到云端。<br>**可以做什么**：确认后本次导出会标记为"知情导出"并永久留痕（含时间、范围、条数、路径），无法删除该记录。若非必要，建议改选本地目录。 | 确认知情导出 / 改选目录 | warning |
| `path.export.informed_done` | 知情导出完成 | 已完成知情导出，共 {count} 条，文件在 `{dir}`。该次导出已永久留痕，可在"导出记录"中查看。 | 查看导出记录 | success |
| `path.backup.sync_dir_blocked` | 备份目标位于同步/云盘目录（P1） | **发生了什么**：备份目标 `{dir}` 是同步或云盘目录，备份包会被上传到云端（备份包本身已加密，但路径位置不符合安全约定）。<br>**可以做什么**：请改选本地非同步目录，或勾选确认框走"知情导出"留痕放行。 | 改选目录 / 我已知晓，知情导出 | warning |
| `path.mark_cloud_dir.done` | 用户手动标记云盘同步目录 | 已把 `{dir}` 标记为云盘同步目录，之后导入到该目录的导出会被拦截。 | 知道了 | success |
| `path.mark_cloud_dir.invalid` | 标记的目录与数据/安装目录重叠 | **发生了什么**：`{dir}` 与数据目录或安装目录重叠，不能标记为云盘同步目录。<br>**可以做什么**：请选择独立的目录进行标记。 | 重新选择 | error |
| `path.verify.failed` | 路径规范化校验失败（无法解析真实路径） | **发生了什么**：无法确认 `{dir}` 的真实位置（可能包含无法解析的链接或权限不足），为避免数据外传已中止本次操作。<br>**可以做什么**：请改选一个普通本地目录后重试。 | 重新选择 | error |

### 4.2 导出过程与结果（FR-045/046/047/048）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `export.confirm.count` | 导出确认页 | 即将导出 {count} 条记录（当前筛选的全部命中结果，不只是当前页）。 | 确认导出 / 返回 | info |
| `export.word.field_missing` | 模板栏目对应字段缺失 | 导出完成。{field} 等 {count} 个栏目在部分记录中无数据，已按模板留空保留栏目，未做任何填充。 | 打开文件 / 知道了 | info |
| `export.word.version_skipped` | 指定"第 N 版"但版本数不足 | **发生了什么**：{count} 位人才的简历版本不足 {version}，已跳过并列入失败清单。<br>**可以做什么**：可以改为"每人最新版"重新导出，或查看失败清单确认是哪些人才。 | 查看失败清单 / 改为最新版导出 | warning |
| `export.word.duplicate_filename` | 导出文件名重名 | 已自动为 {count} 个重名文件加上序号，并保存了文件名映射表。 | 知道了 | info |
| `export.original.snapshot_as_txt` | 导出无附件的页面快照原件 | {count} 条记录没有附件文件（在线简历），已导出为结构化文本 `.txt`。 | 知道了 | info |
| `export.excel.formula_injection` | 字段值以 `=`、`+`、`-`、`@` 开头 | 已对 {count} 个可能被识别为公式的单元格做安全处理，导出文件可正常打开。 | 知道了 | info |
| `export.file.exists` | 目标文件已存在 | **发生了什么**：`{dir}` 下已存在同名文件。<br>**可以做什么**：可以改名保存、覆盖原文件，或取消本次导出。 | 改名保存 / 覆盖 / 取消 | warning |
| `export.target.no_space` | 导出目标磁盘空间不足 | **发生了什么**：导出失败，`{dir}` 所在磁盘剩余空间不足。<br>**可以做什么**：请清理该磁盘空间或改选其他磁盘后重试；已导出 {count} 条的文件保留在 `{dir}`。 | 改选目录 / 重试 | error |
| `export.result.partial_success` | 部分成功 | **发生了什么**：导出完成，{count} 条成功、{count} 条失败。<br>**可以做什么**：失败清单列出了原因，可以查看后重试。 | 查看失败清单 / 重试失败项 | warning |
| `export.result.failed` | 全部失败 | **发生了什么**：导出失败，{count} 条记录均未导出成功。<br>**可以做什么**：请查看失败原因后重试，或改选其他目录。 | 查看失败清单 / 重试 | error |
| `export.record.kept_forever` | 用户查看导出记录说明 | 导出记录永久保存、不可删除，记录包含时间、范围、条数与路径。 | 知道了 | info |
| `export.recycle_bin.scope_note` | 从回收站发起导出 | 本次导出范围为回收站内容，已在导出记录中标注范围。回收站记录不参与常规"全部"导出。 | 知道了 | info |

---

## 5. 彻底删除与回收站（FR-053、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `delete.soft.confirm` | 用户发起删除人才 | **发生了什么**：删除后该人才会进入回收站，{days} 天内可以恢复。<br>**可以做什么**：回收站到期前 7 天会提醒；到期后是否自动彻底删除由你在设置中决定（默认关闭）。 | 移入回收站 / 取消 | warning |
| `delete.soft.done` | 软删除完成 | 已移入回收站，可在 {days} 天内恢复。 | 查看回收站 / 撤销 | success |
| `delete.restore.done` | 从回收站恢复 | 已恢复该人才及其关联数据。 | 查看人才 | success |
| `delete.purge.confirm` | 用户发起彻底删除 | **发生了什么**：彻底删除后该人才的姓名、手机号、邮箱等个人信息会被替换为匿名标识，简历原件文件会被物理删除，**无法恢复**。<br>**可以做什么**：删除前请注意以下残留位置：<br>① 已导出到产品外的文件不受方寸阁控制；<br>② 手动备份、未过期的自动备份中可能仍保留该人才副本；<br>③ 已同步到其他机器的同步包中可能仍保留副本。<br>上述副本需你自行处理或等待其过期。 | 我已确认，彻底删除 / 取消 | warning |
| `delete.purge.confirm_no_backup` | 彻底删除且从未执行过备份 | **发生了什么**：彻底删除后该人才无法恢复，且你**从未执行过备份**，删除后没有任何可回溯的副本。<br>**可以做什么**：建议先做一次备份再删除；若确认不再需要该人才，可以继续彻底删除。 | 先备份 / 我已确认，彻底删除 / 取消 | warning |
| `delete.purge.done` | 彻底删除完成 | 已彻底删除并完成级联脱敏：个人信息已匿名化、原件已物理删除、关联的投递/版本/备注已同步脱敏。时间线与导出记录保留了操作类型与时间戳，漏斗统计已按脱敏后的数据重算。 | 知道了 | success |
| `delete.purge.tombstone_note` | 彻底删除后说明墓碑 | 已生成删除墓碑，用于防止该人才在备份恢复或同步重放时意外复活。墓碑不含任何个人信息，会长期保留。 | 知道了 | info |
| `delete.recycle.expiring_soon` | 回收站条目距到期不足 7 天 | 回收站中有 {count} 条人才将在 {days} 天后到期。到期后是否自动彻底删除取决于你的设置（当前：{status}）。 | 查看回收站 / 知道了 | info |
| `delete.recycle.auto_purge_off` | 用户查看自动彻底删除设置 | 自动彻底删除当前为关闭状态，回收站中的人才不会自动清除，需要你手动彻底删除。 | 知道了 | info |
| `delete.sanitize.failed` | 级联脱敏过程失败 | **发生了什么**：彻底删除过程中脱敏失败，已回滚全部改动，该人才的数据保持原状。<br>**可以做什么**：可以重试一次；若仍失败，请在"设置-日志"中导出日志并反馈。 | 重试 / 打开日志目录 | error |
| `delete.residue.backup_exists` | 彻底删除时存在未过期备份 | 提示：当前存在 {count} 份未过期的备份，其中可能仍包含该人才的副本，备份保留期限为 {days} 天。 | 知道了 | info |
| `delete.residue.sync_pack_exists` | 彻底删除时存在已同步包（P1） | 提示：已有 {count} 个同步包同步到其他机器，其中可能仍包含该人才的副本；墓碑会优先传播并在其他机器执行同等脱敏。 | 知道了 | info |

---

## 6. 容量预警（NFR-38、P0）

> ⚠️ **措辞已按 Q1=C 调整**：原 SRS NFR-38/AC-53 的"更换数据目录"改为"更换安装位置"（数据随安装位置一起）。

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `capacity.warning.low_space` | 数据目录剩余空间低于阈值（10% 或 20GB 取较小值） | **发生了什么**：数据目录所在磁盘 `{dir}` 剩余空间仅剩 {size}（{pct}），继续导入可能因空间不足而失败。<br>**可以做什么**：可以清理磁盘空间，或在"设置"中更换安装位置到空间更大的磁盘（数据会随程序一起迁移）。 | 查看占用构成 / 更换安装位置 / 知道了 | warning |
| `capacity.usage.breakdown` | 用户查看占用构成 | 占用构成：简历原件 {size}、检索索引 {size}、邮箱与插件记录 {size}、其他 {size}，合计 {size}。方寸阁不按访问热度迁移原件，容量只能通过更换安装位置或接入更大磁盘解决。 | 更换安装位置 / 知道了 | info |
| `capacity.error.no_space` | 空间不足导致写入失败 | **发生了什么**：写入失败，`{dir}` 所在磁盘空间已满。<br>**可以做什么**：请清理该磁盘空间，或更换安装位置到空间更大的磁盘，然后重试。已保存的数据不受影响。 | 清理后重试 / 更换安装位置 | error |
| `capacity.migrate.confirm` | 用户发起更换安装位置 | **发生了什么**：更换安装位置会把程序与全部数据（当前约 {size}）复制到新位置，复制完成并校验通过后才切换。<br>**可以做什么**：迁移期间需要占用约 {size} 的额外空间，请确认目标磁盘有足够剩余空间；迁移失败会自动回滚到原位置，数据不会丢失。 | 确认迁移 / 取消 | warning |
| `capacity.migrate.conflict` | 目标位置已存在方寸阁数据 | **发生了什么**：目标位置 `{dir}` 中已存在方寸阁数据。<br>**可以做什么**：方寸阁不会自动合并两份数据。请选择采用目标位置的数据（当前数据将不再使用），或取消本次迁移。 | 采用目标数据 / 取消 | warning |
| `capacity.migrate.done` | 迁移完成 | 已完成迁移，程序与数据现在位于 `{dir}`，原位置的数据仍保留（可手动删除）。 | 知道了 | success |
| `capacity.migrate.rolled_back` | 迁移失败已回滚 | **发生了什么**：迁移失败，已自动回滚到原位置 `{dir}`，数据未受影响。<br>**可以做什么**：请确认目标磁盘空间充足且有写入权限后重试。 | 重试 / 知道了 | error |
| `capacity.external_disk.detached` | 安装位置所在磁盘/目录不可用 | **发生了什么**：数据目录 `{dir}` 不可用（磁盘未连接、盘符变化或目录被移动）。<br>**可以做什么**：请重新定位到原数据目录；方寸阁不会自动新建空库，以免覆盖你的原有数据。 | 重新定位 / 知道了 | error |

---

## 7. 单实例锁与数据目录（2.2、AC-52、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `dirlock.already_open` | 同一数据目录已被另一实例打开 | **发生了什么**：数据目录 `{dir}` 正在被另一个方寸阁窗口使用。<br>**可以做什么**：请切换到已打开的窗口继续操作；若那个窗口已无响应，可以结束后再重新打开方寸阁。 | 知道了 | error |
| `dirlock.stale_cleared` | 启动时发现残留锁且进程已不存在 | 检测到上次未正常退出，已自动清理残留的锁文件，数据未受影响。 | 知道了 | info |
| `dataptr.first_launch.choice` | 指针丢失或指向不可用，首次启动 | **发生了什么**：方寸阁没有找到可用的数据目录。<br>**可以做什么**：请选择如何继续：新建空库（从零开始）、采用已有的数据目录（指向你之前的 data 文件夹）、从备份恢复，或加入多机同步。 | 新建空库 / 采用已有目录 / 从备份恢复 / 加入同步 | warning |
| `dataptr.recent_pointer.confirm` | 安装实例映射未命中，回退到用户级最近指针 | **发生了什么**：在 `{dir}` 发现你上次使用的数据目录。<br>**可以做什么**：确认采用该目录继续使用，或选择其他数据目录。 | 采用该目录 / 选择其他 | warning |
| `dataptr.reinstall.old_data_found` | 重装到不同安装目录且发现旧 data（Q4=C3） | **发生了什么**：在旧安装目录 `{dir}` 发现方寸阁数据（约 {size}）。<br>**可以做什么**：请选择如何处理：迁移到新安装目录（推荐，迁移期间需约 {size} 额外空间）、继续指向旧目录（旧目录请勿删除）、或新建空库（旧数据仍留在原处）。 | 迁移到新位置 / 指向旧目录 / 新建空库 | warning |
| `dataptr.reinstall.migrate_no_space` | 迁移空间不足 | **发生了什么**：新位置 `{dir}` 剩余空间不足（需要约 {size}，可用 {size}），无法迁移。<br>**可以做什么**：可以清理新位置所在磁盘后重试，或选择"指向旧目录"继续使用旧数据。 | 清理后重试 / 指向旧目录 | error |
| `dataptr.multi_install.unify` | 检测到多份安装指向不同 data（Q5=D2） | **发生了什么**：检测到本机有多份方寸阁安装，且各自指向不同的数据目录。<br>**可以做什么**：方寸阁只允许使用一份数据。请选择保留哪一份数据，另一份将不再被使用（文件仍保留，需你手动处理）。 | 选择保留的数据 / 知道了 | warning |
| `dataptr.schema_too_new` | 库结构版本高于当前客户端 | **发生了什么**：该数据目录已被更新版本的方寸阁升级过（数据版本 {version}，当前客户端支持到 {version}）。<br>**可以做什么**：请升级方寸阁到最新版本后再打开；方寸阁不支持降级打开，以免损坏数据。 | 知道了 | error |
| `dataptr.uninstall.data_kept` | 卸载完成页 | 方寸阁已卸载。**你的数据没有删除**，仍保存在 `{dir}`。重新安装方寸阁后会自动找到这份数据。 | 打开数据目录 / 知道了 | info |

---

## 8. 漏斗与统计（FR-049/050、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `funnel.conservation.ok` | 守恒校验通过 | 守恒校验通过：各环节"进入数 = 当前留存 + 流失 + 回退 + 淘汰 + 转出"，差额为 0。 | 知道了 | success |
| `funnel.conservation.mismatch` | 守恒校验失败（差额不为 0） | **发生了什么**：漏斗守恒校验未通过（{stage_from} 环节差额 {count}），这属于程序异常，统计结果可能不准确。<br>**可以做什么**：可以点击"重新计算"重试；若仍不一致，请在"设置-日志"中导出日志并反馈。 | 重新计算 / 打开日志目录 | error |
| `funnel.conversion.zero_denominator` | 转化率分母为 0 | 该环节没有进入记录，转化率无法计算，显示为"—"。 | 知道了 | info |
| `funnel.conversion.over_100` | 转化率超过 100% | 该环节转化率为 {pct}，超过 100% 是因为存在转入记录（转入不计入进入数）。 | 知道了 | info |
| `funnel.window.shown` | 用户查看时间窗口说明 | 当前统计窗口：{window}，判定所用流程模板版本 {version}。窗口结束后发生的状态变化不会改变该窗口的结果。 | 知道了 | info |
| `funnel.drill.count_mismatch` | 下钻明细条数与分栏数字不一致 | **发生了什么**：下钻明细条数（{count}）与漏斗数字（{count}）不一致，这属于程序异常。<br>**可以做什么**：请刷新漏斗后重试；若仍不一致，请在"设置-日志"中导出日志并反馈。 | 刷新 / 打开日志目录 | error |
| `funnel.desensitized.note` | 漏斗含已脱敏投递 | 本统计已排除彻底删除（已脱敏）的人才，守恒等式按脱敏后的投递集合重算。 | 知道了 | info |
| `funnel.transferred_in.note` | 用户查看转入数说明 | 转入数仅作展示，不计入守恒等式；转出数按队列条数计，且不计淘汰。 | 知道了 | info |
| `funnel.empty_state` | 无投递数据 | 当前没有投递记录，漏斗暂无数据。可以在职位下创建投递后再查看。 | 去创建投递 | info |

---

## 8.1 检索与任务历史界面（FR-002/FR-005⑥、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `search.page.title` | 检索页标题 | 简历检索 | — | info |
| `search.page.subtitle` | 检索页副标题 | 检索范围覆盖已入库版本的解析字段与原始全文；回收站、已合并记录与解析失败未入库的简历不出现。 | — | info |
| `search.page.placeholder` | 检索框占位 | 输入关键词（姓名、公司、学校、正文内容） | — | info |
| `search.page.btn` | 检索按钮 | 检索 | — | info |
| `search.page.searching` | 检索中 | 检索中… | — | info |
| `search.page.hint` | 检索方式提示 | 提示：2 字词（如「张三」）走包含匹配，3 字及以上走全文索引。 | — | info |
| `search.page.result_title` | 检索结果标题 | 命中 {count} 条 | — | info |
| `search.page.result_truncated` | 结果被截断 | 命中 {total} 条（展示前 {count} 条） | — | info |
| `search.page.empty_title` | 无结果标题 | 无匹配结果 | — | info |
| `search.page.empty_desc` | 无结果说明 | 换一个关键词试试，或检查拼写。 | — | info |
| `search.relevance.exact_contact` | 相关度标签 | 手机/邮箱精确 | — | info |
| `search.relevance.exact_name` | 相关度标签 | 姓名精确 | — | info |
| `search.relevance.contains_name` | 相关度标签 | 姓名包含 | — | info |
| `search.relevance.contains_org` | 相关度标签 | 公司/学校包含 | — | info |
| `search.relevance.content_hit` | 相关度标签 | 正文命中 | — | info |
| `search.tag.not_current` | 非当前版本标签 | **发生了什么**：命中的是非当前简历版本。<br>**可以做什么**：点击可定位到该版本并高亮命中片段。 | — | warning |
| `search.too_broad` | 达到 200 条上限 | **发生了什么**：命中结果已达 200 条上限。<br>**可以做什么**：条件过宽，请补充其他条件（如公司、学校、职位）以缩小范围。 | 知道了 | warning |
| `task.page.title` | 任务历史页标题 | 导入任务历史 | — | info |
| `task.page.subtitle` | 任务历史页副标题 | 可回看每次导入的时间、逐文件清单与六类计数。 | — | info |
| `task.page.refresh` | 刷新按钮 | 刷新 | — | info |
| `task.page.list_title` | 任务列表标题 | 任务列表 | — | info |
| `task.page.detail_title` | 任务明细标题 | 任务明细 · {time} | — | info |
| `task.page.collapse` | 收起按钮 | 收起 | — | info |
| `task.page.btn_detail` | 明细按钮 | 明细 | — | info |
| `task.page.empty_title` | 无任务标题 | 暂无导入记录 | — | info |
| `task.page.empty_desc` | 无任务说明 | 导入简历后，任务历史会出现在这里。 | — | info |
| `task.page.empty_items` | 无条目 | 无条目 | — | info |
| `task.page.retry_notice` | 重试任务提示 | 本任务为重试生成，关联原任务 {task_id}；原任务计数保持不变。 | — | info |
| `task.mode.single_upload` | 导入方式显示 | 手动单份 | — | info |
| `task.mode.multi_select` | 导入方式显示 | 批量多选 | — | info |
| `task.mode.drag_drop` | 导入方式显示 | 拖拽 | — | info |
| `task.mode.folder` | 导入方式显示 | 文件夹 | — | info |
| `task.status.running` | 任务状态 | 进行中 | — | info |
| `task.status.completed` | 任务状态 | 已完成 | — | info |
| `task.status.partially_succeeded` | 任务状态 | 部分成功 | — | info |
| `task.status.cancelled` | 任务状态 | 已取消 | — | info |
| `task.status.interrupted` | 任务状态 | 中断 | — | info |
| `task.col.started_at` | 列表列头 | 开始时间 | — | info |
| `task.col.mode` | 列表列头 | 方式 | — | info |
| `task.col.status` | 列表列头 | 状态 | — | info |
| `task.col.conservation` | 列表列头 | 守恒 | — | info |
| `task.conservation.ok` | 守恒正常 | 差额 0 | — | info |
| `task.conservation.err` | 守恒违规 | **发生了什么**：本次导入的结果统计不一致（差额 {count}），这属于程序异常。<br>**可以做什么**：请在「设置-日志」中导出日志并反馈；已成功的文件不受影响。 | 打开日志目录 | error |
| `task.col.failure_code` | 明细列头 | 失败代码 | — | info |
| `task.col.failure_stage` | 明细列头 | 失败阶段 | — | info |
| `ui.loading` | 通用加载提示 | 处理中… | — | info |
| `ui.empty.dash` | 通用空值占位 | — | — | info |

---

## 9. 校验与通用错误（P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `validation.headcount.positive` | 招聘人数非正整数 | **发生了什么**：招聘人数必须为正整数。<br>**可以做什么**：请输入大于 0 的整数。 | 知道了 | error |
| `validation.salary.range` | 薪资下限大于上限 | **发生了什么**：薪资下限不能大于上限。<br>**可以做什么**：请调整下限或上限，或改为"面议"。 | 知道了 | error |
| `validation.date.range` | 日期区间开始晚于结束 | **发生了什么**：开始日期不能晚于结束日期。<br>**可以做什么**：请调整起止日期。 | 知道了 | error |
| `validation.phone.format` | 手机号格式非法 | **发生了什么**：手机号 `{value}` 格式不正确。<br>**可以做什么**：请输入有效的手机号（含区号的固话请写完整，如 `010-88886666`）。 | 知道了 | error |
| `validation.email.format` | 邮箱格式非法 | **发生了什么**：邮箱 `{value}` 格式不正确。<br>**可以做什么**：请输入有效的邮箱地址（如 `name@example.com`）。 | 知道了 | error |
| `validation.primary.duplicate` | 同一人才设置多个主号码/主邮箱 | **发生了什么**：同一人才只能有一个主号码和一个主邮箱。<br>**可以做什么**：请先取消原有的主项，再设置新的。 | 知道了 | error |
| `validation.current_version.duplicate` | 同一人才存在多个当前版本 | **发生了什么**：该人才存在多个"当前版本"标记，这属于程序异常。<br>**可以做什么**：请在版本历史中手动指定一个当前版本；若反复出现，请在"设置-日志"中导出日志并反馈。 | 手动指定 / 打开日志目录 | error |
| `validation.import.conservation` | 导入六类计数不守恒 | 见 `import.result.conservation_mismatch` | — | — |
| `validation.funnel.conservation` | 漏斗守恒差额不为 0 | 见 `funnel.conservation.mismatch` | — | — |
| `validation.append_only` | 尝试修改只追加表 | **发生了什么**：该记录写入后不允许修改或删除（操作时间线与导出记录为只增不改）。<br>**可以做什么**：如需更正，请通过新增记录的方式处理；这是设计约束，不是故障。 | 知道了 | error |
| `validation.required.missing` | 必填字段为空 | **发生了什么**：{field} 为必填项。<br>**可以做什么**：请补充该字段后保存。 | 知道了 | error |
| `validation.length.exceeded` | 字段超长 | **发生了什么**：{field} 超出长度上限（{limit} 字符）。<br>**可以做什么**：请精简内容后重试。 | 知道了 | error |
| `validation.job.has_applications` | 尝试删除有投递的职位 | **发生了什么**：该职位下已有 {count} 条投递，不能删除。<br>**可以做什么**：请改为把职位状态置为"已关闭"；已关闭的职位不再能创建新投递，历史投递仍可查看。 | 改为已关闭 / 取消 | error |
| `validation.job.closed_no_create` | 向已关闭/暂停/草稿职位创建投递 | **发生了什么**：该职位当前状态为"{status}"，只有"招聘中"的职位可以创建投递。<br>**可以做什么**：请先把职位状态改为"招聘中"，或选择其他招聘中的职位。 | 知道了 | error |
| `validation.stage.terminate_reason_required` | 终止投递未填原因 | **发生了什么**：终止投递必须填写原因。<br>**可以做什么**：请选择或填写终止原因后确认。 | 知道了 | error |
| `validation.stage.regress_reason_required` | 入职后回退未填原因 | **发生了什么**：入职后的回退属于纠错操作，必须填写原因。<br>**可以做什么**：请填写回退原因后确认。 | 知道了 | error |
| `validation.app.duplicate_in_progress` | 同职位已存在进行中投递 | **发生了什么**：该人才在此职位下已有一条进行中投递。<br>**可以做什么**：请在已有投递上继续推进阶段；若要重新投递，需要先把原投递终止。 | 查看已有投递 / 取消 | error |

---

## 10. 系统与安装（2.2、NFR-24/26/30/31、P0）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `app.upgrade.available` | 检测到新版本 | 有新版本可用（{version}）。升级为整包重装，升级前会自动生成可回滚快照。 | 立即升级 / 稍后 | info |
| `app.upgrade.running_blocked` | 客户端运行中尝试升级 | **发生了什么**：方寸阁正在运行，无法在运行中升级。<br>**可以做什么**：请先保存当前工作并退出方寸阁，再执行升级。 | 知道了 | error |
| `app.upgrade.snapshot_created` | 升级前生成快照 | 已生成升级前快照（加密保存于 `{dir}`，保留 {days} 天后自动清理）。升级失败会自动回滚。 | 知道了 | info |
| `app.upgrade.failed_rolled_back` | 升级失败已回滚 | **发生了什么**：升级失败，已自动回滚到升级前的程序与数据状态，你的数据未受影响。<br>**可以做什么**：请重试升级；若反复失败，请在"设置-日志"中导出日志并反馈。 | 重试升级 / 打开日志目录 | error |
| `app.upgrade.success` | 升级成功 | 已升级到 {version}，数据完整可用。升级前的快照保留 {days} 天。 | 知道了 | success |
| `app.log.disabled` | 用户关闭日志 | 本地日志已关闭。方寸阁不会上传任何数据或统计信息。 | 知道了 | info |
| `app.log.purge` | 日志到期清理 | 已清理 {days} 天前的本地日志。日志保存在 `{dir}`，始终脱敏，不含简历正文、手机号、邮箱或凭据。 | 打开日志目录 | info |
| `app.desensitize.on` | 用户开启脱敏展示 | 已开启手机号与邮箱的脱敏展示。这只影响界面显示，列表与详情会隐藏部分数字；日志始终脱敏，不受此开关影响。 | 知道了 | info |
| `app.desensitize.off` | 用户关闭脱敏展示 | 已关闭脱敏展示，手机号与邮箱将完整显示。日志始终脱敏，不受此开关影响。 | 知道了 | info |
| `app.unexpected.error` | 未预期的程序异常 | **发生了什么**：方寸阁遇到未预期的错误，当前操作未完成。<br>**可以做什么**：可以重试一次；若反复出现，请在"设置-日志"中导出日志并反馈（导出前请确认日志已脱敏，日志中不含简历正文与个人信息）。 | 重试 / 打开日志目录 | error |
| `app.offline.note` | 用户查看联网说明 | 方寸阁的解析、检索、统计等核心功能全部在本机离线完成，**运行期不发起任何网络请求**。仅在以下情况联网：邮箱同步（连接你授权的邮箱服务器）、浏览器插件本机通道、多机同步读写你指定的网盘目录。**WebView2 运行时由安装程序在安装时检测并下载，安装完成后程序运行期不再联网。** | 知道了 | info |
| `app.school_lib.version` | 用户查看院校标签库 | 内置院校标签库版本：{version}（随产品升级更新，运行时不联网）。方寸阁不内置 QS 排名数据，按院校排名筛选请使用"毕业院校"多值筛选或自定义标签。 | 知道了 | info |

### 10.1 依赖自检与组件降级（P0，新增）

> 对应架构基线 V0.3 §2.5「启动期自检清单」。**全部自检为纯本地操作，全程不发任何网络请求**（EXT-07）。
> 组件缺失时**降级可用**（不阻断启动），但降级状态**不得计入 AC-33 验收通过**，必须提供"修复安装"入口。

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `depcheck.webview2.missing` | 启动期未检测到 WebView2 运行时 | **发生了什么**：未检测到 WebView2 运行时，方寸阁的界面无法显示。<br>**可以做什么**：请从 Microsoft 官方页面下载并安装 WebView2 运行时后重新打开方寸阁。**方寸阁不会自动下载**（运行期不发起任何网络请求）。 | 打开官方下载页 / 重新检测 | error |
| `depcheck.webview2.too_old` | WebView2 版本低于最低要求 | **发生了什么**：已安装的 WebView2 运行时版本过低（当前 {version}，需要 {limit} 及以上）。<br>**可以做什么**：请从 Microsoft 官方页面升级 WebView2 运行时后重新打开方寸阁。方寸阁不会自动下载。 | 打开官方下载页 / 重新检测 | error |
| `depcheck.webview2.ok` | 自检通过 | 依赖自检通过（WebView2 {version}）。 | 知道了 | success |
| `depcheck.install_dir.incomplete` | 程序清单文件缺失或校验值不符 | **发生了什么**：方寸阁的程序文件不完整（缺失或损坏：{field}），可能无法正常工作。<br>**可以做什么**：请重新运行安装程序修复安装；你的数据目录不受影响。 | 修复安装 / 知道了 | error |
| `depcheck.ocr_model.missing` | onnxruntime 或 OCR 模型文件缺失/校验失败 | **发生了什么**：本地 OCR 组件缺失或已损坏，图片与扫描件简历暂时无法识别。<br>**可以做什么**：PDF、Word、PPT、HTML 等文本型简历仍可正常解析。请重新运行安装程序修复安装以恢复 OCR 功能。 | 修复安装 / 知道了 | warning |
| `depcheck.pdfium.missing` | pdfium 二进制缺失/校验失败 | **发生了什么**：PDF 解析组件缺失或已损坏，PDF 简历暂时无法解析。<br>**可以做什么**：Word、PPT、图片、HTML 简历仍可正常解析。请重新运行安装程序修复安装以恢复 PDF 解析。 | 修复安装 / 知道了 | warning |
| `depcheck.libreoffice.missing` | LibreOffice 便携子集缺失或无法执行 | **发生了什么**：DOC / PPT（旧版格式）解析组件缺失或无法运行，这两种格式暂时无法解析。<br>**可以做什么**：PDF、DOCX、PPTX、图片、HTML 简历仍可正常解析。请重新运行安装程序修复安装；或请候选人提供 DOCX / PDF 版本。 | 修复安装 / 知道了 | warning |
| `depcheck.school_lib.missing` | 院校标签库缺失或版本不匹配 | **发生了什么**：内置院校标签库缺失，985 / 211 / 双一流快捷筛选暂时不可用。<br>**可以做什么**：仍可使用"毕业院校"多值筛选或自定义标签。请重新运行安装程序修复安装以恢复快捷筛选。 | 修复安装 / 知道了 | warning |
| `depcheck.degraded.summary` | 存在一项或多项组件降级 | **发生了什么**：方寸阁以**降级模式**运行，{count} 项功能暂时不可用（{field}）。<br>**可以做什么**：可以继续使用其余功能，或重新运行安装程序修复安装。降级状态下的解析结果不作为完整功能验收依据。 | 修复安装 / 知道了 | warning |
| `depcheck.data_dir.not_writable` | 数据目录不可写 | **发生了什么**：数据目录 `{dir}` 无法写入，方寸阁无法保存数据。<br>**可以做什么**：请检查该目录的权限设置，或在"设置"中更换安装位置。 | 更换安装位置 / 知道了 | error |
| `depcheck.data_dir.cloud` | 数据目录位于云盘/同步目录 | **发生了什么**：数据目录 `{dir}` 位于云盘或同步目录中，简历等明文数据会被自动同步到云端。<br>**可以做什么**：方寸阁不允许把数据放在这类位置，且不提供"知情放行"。请在"设置"中更换安装位置到本地非同步目录。 | 更换安装位置 | error |
| `depcheck.result.logged` | 自检结果写入运行日志 | 依赖自检结果已记入本地运行日志（`{dir}`）。自检全程在本机完成，未发起任何网络请求。 | 打开日志目录 | info |
| `depcheck.repair.confirm` | 用户点击"修复安装" | **发生了什么**：修复安装会重新运行安装程序，替换损坏的程序文件。<br>**可以做什么**：你的数据目录、配置与日志都不受影响。修复完成后请重新打开方寸阁。 | 继续修复 / 取消 | info |

> **实现约束**：本节所有文案对应的自检逻辑必须**零网络请求**；`depcheck.webview2.missing` / `too_old` 的"打开官方下载页"按钮由**用户点击触发**，属用户主动行为，不计入产品自动出站。

---

## 11. 邮箱同步结果状态与授权异常（FR-057、P1）

> P1 交付，但文案表须一并冻结（NFR-37 明确要求覆盖）。E23~E26 按 D6 在 P0 不建表。

### 11.1 账户级授权状态（E23）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `email.auth.pending` | 未绑定、授权过期或被撤销 | **发生了什么**：邮箱尚未授权或授权已失效，自动同步已暂停，本次没有新增任何数据。<br>**可以做什么**：请重新授权邮箱后恢复同步。 | 重新授权 | warning |
| `email.auth.failed` | 用户拒绝授权、凭证无效或认证失败 | **发生了什么**：邮箱授权失败（原因：{reason}），本次没有新增任何数据。<br>**可以做什么**：请检查邮箱地址与密码（或重新获取授权）后重试。 | 重新授权 / 查看原因 | error |
| `email.auth.cert_changed` | 已信任证书指纹变化 | **发生了什么**：邮箱服务器的证书指纹发生变化，为安全起见已停止同步。<br>**可以做什么**：请确认该变化是否为邮箱服务商正常更新；确认后重新确认并恢复同步。 | 重新确认 / 停止同步 | warning |
| `email.auth.revoked` | 用户主动解除绑定 | 已解除邮箱绑定，授权凭据已从本机立即删除。历史同步记录仍保留引用。 | 知道了 | info |

### 11.2 附件级结果状态（E24，八类）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `email.result.success` | 附件解析入库成功 | 已成功导入 `{file_name}`，关联到人才 {talent}。 | 查看人才 | success |
| `email.result.failed` | 连接/传输/内容/解析类失败 | **发生了什么**：`{file_name}` 处理失败（{reason}），未保存任何数据。<br>**可以做什么**：可以点击重试；格式不支持、文件加密或损坏不会自动重试，需要你处理后手动重试。 | 重试 / 查看原因 | error |
| `email.result.duplicate` | 已处理过（账户＋文件夹＋服务器唯一标识＋附件序号） | `{file_name}` 已处理过（{reason}），已跳过，未重复解析或入库。 | 知道了 | info |
| `email.result.suspected_duplicate` | 命中库内人才主判据 | **发生了什么**：`{file_name}` 的{field}与已有人才一致，疑似同一人。<br>**可以做什么**：已进入待处理清单，方寸阁不会自动新建或合并，请人工裁决。 | 去处理 | warning |
| `email.result.data_missing` | 无附件或附件为空 | 该邮件没有附件或附件为空，未生成人才记录。 | 知道了 | info |
| `email.result.expired_undecided` | 疑似重复超 90 天未裁决 | **发生了什么**：`{file_name}` 的疑似重复事项已超过 {days} 天未裁决，待裁决内容已删除。<br>**可以做什么**：若仍需处理，可以重新同步该邮件。 | 知道了 | info |
| `email.result.pending_auth` | 同步时授权异常 | 见 `email.auth.pending` | — | — |
| `email.result.auth_failed` | 同步时认证失败 | 见 `email.auth.failed` | — | — |

### 11.3 同步过程与异常

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `email.sync.started` | 手动/自动同步开始 | 正在同步邮箱 `{account}` 的 {folder}，同步在后台进行。 | 查看进度 | info |
| `email.sync.interrupted` | 网络中断或客户端关闭 | **发生了什么**：同步被中断（{reason}），已成功的附件不会重复处理。<br>**可以做什么**：可以从断点继续同步。 | 继续同步 / 知道了 | warning |
| `email.sync.connect_retry` | 连接失败自动重试（5/15/45 分钟） | **发生了什么**：连接邮箱失败，将在 {minutes} 分钟后自动重试（第 {n}/3 次）。<br>**可以做什么**：可以手动重试，或检查网络与邮箱服务器设置。 | 立即重试 / 取消 | warning |
| `email.sync.connect_failed_final` | 3 次重试均失败 | **发生了什么**：连接邮箱 `{account}` 失败，已重试 3 次，本次同步未完成。<br>**可以做什么**：请检查网络与邮箱服务器设置后手动重试。 | 手动重试 / 查看设置 | error |
| `email.sync.readonly.note` | 用户查看只读说明 | 邮箱同步全程只读：方寸阁不会发送邮件、不会删除邮件、也不会修改邮件的已读状态。 | 知道了 | info |
| `email.sync.credential_note` | 用户查看凭据存储说明 | 邮箱授权凭据仅保存在本机的 Windows 系统凭据存储中，不会进入数据目录、不会写入日志、也不会参与备份与同步。恢复备份后需要重新授权。 | 知道了 | info |
| `email.sync.no_attachment_record_off` | 用户关闭"无附件邮件记录" | 已关闭无附件邮件的记录生成，这类邮件不会再产生同步记录（此设置为本机偏好，不参与同步与备份）。 | 知道了 | info |
| `email.sync.partial_success` | 同批部分失败 | **发生了什么**：本次同步 {count} 封邮件，{count} 封成功、{count} 封失败。<br>**可以做什么**：失败清单列出了每封邮件的原因，可以单条或批量重试。 | 查看失败清单 / 重试全部 | warning |

---

## 12. 浏览器插件抓取结果状态与授权异常（FR-058、P1）

### 12.1 配对级状态（E25）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `plugin.pair.pending` | 未配对、配对已解除或令牌过期 | **发生了什么**：浏览器插件尚未与方寸阁配对，或配对已失效，本次不抓取、不缓存任何简历内容。<br>**可以做什么**：请在方寸阁的"设置-浏览器插件"中完成配对。 | 去配对 | warning |
| `plugin.pair.failed` | 配对码错误或用户拒绝授权 | **发生了什么**：插件配对失败（原因：{reason}），未写入任何数据。<br>**可以做什么**：请重新获取配对码后重试。 | 重新配对 / 查看原因 | error |
| `plugin.pair.code_expired` | 配对码超过 10 分钟 | **发生了什么**：配对码已过期（有效期 {minutes} 分钟）。<br>**可以做什么**：请在方寸阁中重新生成配对码。 | 重新生成 | error |
| `plugin.pair.locked` | 连续失败 5 次 | **发生了什么**：配对码连续错误 5 次，已锁定 {minutes} 分钟。<br>**可以做什么**：请等待解锁后再试，或在方寸阁中重新生成配对码。 | 知道了 | error |
| `plugin.pair.unpaired` | 用户解除配对 | 已解除插件配对，插件立即失效，配对令牌已从本机删除。历史抓取记录仍保留引用。 | 知道了 | info |

### 12.2 抓取级结果状态（E26，八类）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `plugin.result.success` | 抓取解析入库成功 | 已成功抓取并导入（来源：{site}），关联到人才 {talent}。 | 查看人才 | success |
| `plugin.result.failed` | 页面结构不识别或附件失败 | **发生了什么**：抓取失败（{reason}），未保存任何数据、未留下草稿。<br>**可以做什么**：可以点击重试；若该页面结构方寸阁暂不支持，请反馈页面地址。 | 重试 / 知道了 | error |
| `plugin.result.duplicate` | 双哈希均相同 | 该页面内容已抓取过（{reason}），已跳过，未产生重复人才或版本。 | 知道了 | info |
| `plugin.result.suspected_duplicate` | 命中库内人才主判据 | **发生了什么**：抓取内容的{field}与已有人才一致，疑似同一人。<br>**可以做什么**：已进入待处理清单，方寸阁不会自动合并，请人工裁决。 | 去处理 | warning |
| `plugin.result.data_missing` | 属已适配简历页但无简历内容 | 该页面没有可抓取的简历内容，未生成人才记录。 | 知道了 | info |
| `plugin.result.expired_undecided` | 疑似重复超 90 天未裁决 | **发生了什么**：该次抓取的疑似重复事项已超过 {days} 天未裁决，待裁决内容已删除。<br>**可以做什么**：若仍需处理，可以重新抓取该页面。 | 知道了 | info |
| `plugin.result.pending_auth` | 抓取时配对异常 | 见 `plugin.pair.pending` | — | — |
| `plugin.result.auth_failed` | 抓取时配对失败 | 见 `plugin.pair.failed` | — | — |

### 12.3 抓取过程与异常

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `plugin.client_not_running` | 客户端未运行、扩展被禁用或通信失败 | **发生了什么**：方寸阁客户端未运行或无法连接，本次不抓取、不写入任何数据。<br>**可以做什么**：请先启动方寸阁客户端后重试。 | 知道了 | warning |
| `plugin.page_not_supported` | 非简历页或非已适配站点 | 暂不支持该页面。方寸阁只在已适配的招聘简历页上抓取。 | 知道了 | info |
| `plugin.dual_source.partial_fail` | 同页在线＋附件双来源部分失败 | **发生了什么**：该页面同时有在线简历和附件，其中{reason}一侧失败。<br>**可以做什么**：已用可用一侧成功入库（附件优先），失败一侧的明细已记录在抓取记录中，可以查看后决定是否重试。 | 查看抓取记录 / 重试 | warning |
| `plugin.privacy.note` | 用户查看插件隐私说明 | 插件只采集当前简历页面的相关内容并通过本机通道传给方寸阁，不采集浏览历史、Cookie、其他标签页或站点凭据，也不会向任何第三方服务器上传数据。 | 知道了 | info |
| `plugin.auto_mode.note` | 用户开启自动模式 | 已开启自动抓取：访问已适配的简历页时会自动抓取一次，其他页面不触发。 | 知道了 | info |
| `plugin.snapshot.no_html` | 用户查看在线简历原件说明 | 在线简历只保存结构化快照与正文文本，不保存可执行的 HTML 页面。 | 知道了 | info |

---

## 13. 同步冲突（FR-056、P1）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `sync.conflict.detected` | 两机同改同一投递或同一备注 | **发生了什么**：检测到 {count} 处冲突（另一台机器也修改了同一记录）。<br>**可以做什么**：方寸阁不会自动覆盖任何一方，两侧修改都已保留。请人工裁决保留哪一侧，裁决结果会记入同步记录。 | 去裁决 / 稍后 | warning |
| `sync.conflict.resolved` | 冲突裁决完成 | 已完成 {count} 处冲突裁决，结果已记入同步记录。 | 查看同步记录 | success |
| `sync.conflict.duplicate_kept` | 只增实体冲突（时间线/合并记录/版本/导出记录） | {count} 条只增记录在两机都存在，已按并集合并保留，无丢失无覆盖。 | 知道了 | info |
| `sync.first_join.choice` | 新机首次接入 | **发生了什么**：这是新机器首次加入同步，不能用空库直接参与合并。<br>**可以做什么**：请选择接收对端的全量基线包，或先从备份恢复，再接入增量同步。首次全量包会在同步日志中留痕。 | 接收全量包 / 从备份恢复 | warning |
| `sync.first_join.done` | 首次接入完成 | 已完成首次接入，两机数据与时间线完全一致。 | 知道了 | success |
| `sync.cipher.note` | 用户查看同步加密说明 | 同步包在离开本机前已端到端加密，网盘侧只能看到密文，密钥不会上传。 | 知道了 | info |
| `sync.recovery_key.lost` | 恢复密钥与全部已配对设备同时丢失 | **发生了什么**：恢复密钥与全部已配对设备都已丢失，同步包与备份无法解密。<br>**可以做什么**：方寸阁无法绕过加密恢复数据。请确认是否还有未同步的本机数据可用。 | 知道了 | error |
| `sync.recovery_key.unsaved_reminder` | 用户未确认保存恢复密钥 | **发生了什么**：你还没有确认保存恢复密钥。自动备份与同步照常执行，但换机恢复时必须用到它。<br>**可以做什么**：请立即离线保存恢复密钥（写在纸上或存入密码管理器），确认后点击「我已保存」。 | 我已保存 / 稍后提醒 | warning |
| `sync.dir.read_write_log` | 用户查看同步目录读写记录 | 方寸阁只读写你指定的本地同步目录，不集成网盘 SDK、不调用其网络能力。读写结果记录在同步日志中。 | 查看同步日志 | info |
| `sync.excluded.note` | 用户查看同步排除项 | 以下内容不参与同步：邮箱凭据、插件配对令牌、配对关系、授权状态、游标、状态事件、本机用户偏好、列配置、同步记录、机器标识与数据目录指针。 | 知道了 | info |

---

## 14. 备份与恢复（FR-052、P1）

| 键 | 触发条件 | 文案 | 操作按钮 | 级别 |
|---|---|---|---|---|
| `backup.started` | 备份开始 | 正在备份全部业务数据（含原件与索引），备份在后台进行。 | 查看进度 | info |
| `backup.done` | 备份完成 | 备份完成（{size}），文件在 `{dir}`。备份包已强制加密，恢复密钥与多机同步为同一密钥体系。 | 打开目录 / 知道了 | success |
| `backup.target.invalid` | 默认备份目标被云盘重定向或未通过路径校验 | **发生了什么**：默认备份目录 `{dir}` 被云盘重定向或未通过路径安全校验，自动备份已暂停。<br>**可以做什么**：请改选本地非同步目录；在改选前自动备份会持续暂停并提示，不会静默跳过。 | 改选目录 | warning |
| `backup.missed_schedule` | 错过计划备份 | **发生了什么**：上次计划的自动备份未执行（{reason}）。<br>**可以做什么**：本次启动会补执行一次；你也可以手动立即备份。 | 立即备份 / 知道了 | warning |
| `backup.failed` | 备份失败 | **发生了什么**：备份失败（{reason}），{dir} 下没有生成完整备份包。<br>**可以做什么**：请检查目标磁盘空间与权限后重试。 | 重试 / 查看原因 | error |
| `backup.restore.confirm` | 恢复前确认 | **发生了什么**：恢复会**覆盖当前全部数据**，当前的人才、投递、备注等都会被备份包中的内容替换。<br>**可以做什么**：建议先备份当前数据再恢复。恢复前会校验备份包完整性，校验和不符会拒绝恢复。 | 我已确认，恢复 / 先备份当前数据 / 取消 | warning |
| `backup.restore.checksum_failed` | 备份包校验和不符 | **发生了什么**：备份包完整性校验失败（校验和不符），已拒绝恢复，当前数据未受影响。<br>**可以做什么**：该备份包可能已损坏或被篡改，请改用其他备份包。 | 知道了 | error |
| `backup.restore.done` | 恢复完成 | 恢复完成，数据完整可读。邮箱授权与插件配对需要重新完成（凭据未随备份恢复）。 | 知道了 | success |
| `backup.restore.reauth_needed` | 恢复后提示重新授权 | 备份不含邮箱凭据、插件配对令牌、邮箱游标与状态事件。请重新授权邮箱并重新配对浏览器插件。 | 去授权 / 稍后 | info |
| `backup.restore.tombstone_merged` | 恢复时合并墓碑 | 已合并当前、备份内、本机副本与同步侧的删除墓碑并统一重放，确保已彻底删除的人才不会复活。 | 知道了 | info |
| `backup.restore.resurrection_risk` | 整机与全部墓碑副本同时丢失 | **发生了什么**：未找到任何墓碑副本，恢复旧备份后可能存在已彻底删除的人才被复活。<br>**可以做什么**：请在人才库中核查是否存在不应出现的人才，并手工彻底删除。 | 去核查 | warning |
| `backup.cipher.note` | 用户查看备份加密说明 | 备份强制加密且不可关闭。数据密钥由设备密钥与恢复密钥双包装：单机未配对或换机时凭恢复密钥即可解包。 | 知道了 | info |
| `backup.key_rotation.note` | 密钥轮换 | 已生成新的数据密钥并重新包装，新备份使用新密钥；旧备份按其密钥版本仍可解密。 | 知道了 | info |

---

## 15. 文案表治理

### 15.1 变更规则

| 项 | 规则 |
|---|---|
| 新增 | 分配新键（不得复用已废弃键），补充触发条件、文案、按钮、级别、优先级 |
| 修改 | 走 changelog，**保留旧键的废弃记录** |
| 废弃 | 标注 `[DEPRECATED]` 并说明替代键，不得直接删除 |
| 冻结 | 本表冻结后成为面向用户文案的唯一来源；实现中任何面向用户的提示必须引用键 |

### 15.2 实现约束

| 约束 | 实现 |
|---|---|
| 唯一来源 | `src-tauri/crates/msgcatalog/messages.toml`；前端通过只读映射引用，**禁止硬编码** |
| 结构校验 | CI 校验：每条文案必须同时含"发生了什么"与"可以做什么"两个段落标记 |
| 变量校验 | CI 校验：文案中的 `{变量}` 必须在 0.3 定义的变量白名单内 |
| 禁止词校验 | CI 校验：文案中不得出现"评估""评价""评分""归档""QS 排名""联系管理员" |
| 覆盖度校验 | CI 校验：九类导入失败、八类邮箱/插件结果状态、授权异常场景必须全部有对应键 |
| 测试 | 每条 P0 文案至少一条单测：触发条件 → 断言返回键与文案含两段结构 |

### 15.3 本版统计

| 分类 | 条数 | 优先级 |
|---|---|---|
| 1 导入/解析失败九类 + 清单 | 13 | P0 |
| 2 导入过程与结果 | 11 | P0 |
| 3 去重与合并 | 18 | P0 |
| 4 导出与路径拦截 | 25 | P0 |
| 5 彻底删除与回收站 | 12 | P0 |
| 6 容量预警 | 8 | P0 |
| 7 单实例锁与数据目录 | 9 | P0 |
| 8 漏斗与统计 | 9 | P0 |
| 9 校验与通用错误 | 17 | P0 |
| 10 系统与安装 | 12 | P0 |
| **10.1 依赖自检与组件降级（新增）** | **13** | **P0** |
| 11 邮箱同步 | 20 | P1 |
| 12 浏览器插件抓取 | 19 | P1 |
| 13 同步冲突 | 10 | P1 |
| 14 备份与恢复 | 13 | P1 |
| **合计（键总数）** | **209** | **P0 147 / P1 62** |
| ↳ 其中引用行（不重复定义） | 6 | 指向已存在的目标键 |
| **实际定义条数** | **203** | 生成至 `messages.toml` |

> **6 条引用行**：`validation.import.conservation`、`validation.funnel.conservation`、
> `email.result.pending_auth`、`email.result.auth_failed`、`plugin.result.pending_auth`、
> `plugin.result.auth_failed` —— 分别指向 `import.result.conservation_mismatch`、
> `funnel.conservation.mismatch`、`email.auth.pending`、`email.auth.failed`、
> `plugin.pair.pending`、`plugin.pair.failed`。生成脚本跳过引用行，避免重复定义。

### 15.4 冻结时已确认的决策

| 编号 | 事项 | **冻结结论** |
|---|---|---|
| **Q-M1** | 文案语气与详略程度 | ✅ **已确认**：保持当前"技术性但可读"风格，句子完整表述事实与建议 |
| **Q-M2** | 错误文案是否加"错误"前缀 | ✅ **已确认：不加前缀**，用 UI 图标区分级别（error / warning / info / success） |
| **Q-M3** | 操作按钮文案统一动词库 | ✅ **已确认**：统一为「知道了 / 取消 / 重试 / 改选目录 / 去处理 / 查看X / 修复安装」 |
| **Q-M4** | P1 文案是否一并冻结 | ✅ **已确认：一并冻结**（62 条 P1 文案入表，NFR-37 明确要求覆盖）；P1 功能交付前这些键不会出现在界面上 |
| **Q-M5** | 是否需要英文版 | ✅ **已确认**：本期仅简体中文（SRS 未要求多语言） |
| **Q-M6** | 知情导出确认框勾选文案 | ✅ **已确认**：采用 AC-48 原文表述「我已知晓该文件可能离开本机」 |

### 15.5 本版相对 V0.1 的变更

| 变更 | 内容 |
|---|---|
| 新增 | 第 10.1 节「依赖自检与组件降级」13 条（对应架构基线 V0.3 §2.5），覆盖 WebView2 缺失/版本过低、安装目录不完整、OCR 模型/pdfium/LibreOffice/院校标签库缺失、降级汇总、数据目录不可写/位于云盘、自检结果留痕、修复安装确认 |
| 修改 | `app.offline.note` 补充说明「运行期不发起任何网络请求」与「WebView2 由安装程序在安装时检测并下载，运行期不再联网」 |
| 修改 | `capacity.usage.breakdown` 措辞由"不提供归档功能"改为"不按访问热度迁移原件"（规避禁用词） |
| 冻结 | Q-M1~Q-M6 全部确认；P1 文案（62 条）一并冻结 |

---

> **冻结后本表成为面向用户提示文案的唯一来源**；实现中任何面向用户的提示必须引用本表键，禁止硬编码。
> SRS NFR-37：「实现时提示文案不得硬编码散落」；NFR-20：「报错提示包含"发生了什么 + 可以做什么"，禁止只报错误码」。
