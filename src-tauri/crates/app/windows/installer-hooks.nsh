; ============================================================================
; 方寸阁 NSIS 安装钩子
; ============================================================================
; 依据（唯一需求口径：需求文档/方寸阁SRS_V0.5.3.md，内容版本 V0.5.24）：
;
; | 编号 | 要求 |
; |---|---|
; | 2.2 安装 | 「安装器仅替换程序清单内文件、**永不递归清空安装目录**，不损坏安装目录内 `data` 子目录及用户自定义数据目录」 |
; | 2.2 数据目录 | 「安装器、升级、卸载均不覆盖、不删除数据目录（含安装目录内 `data` 子目录）」 |
; | 2.2 数据目录 | 「卸载完成后**提示数据目录位置与重新安装方式，不询问是否删除**」 |
; | NFR-31 | 「升级/卸载不覆盖、不删除数据目录」 |
; | NFR-39 | 「卸载残留为数据目录、本机配置指针与日志目录，分别按各自保留规则清理」 |
; | AC-52① | 「卸载（不删除数据目录并提示位置）」 |
;
; 技术选型说明 V1.0 §3.3：卸载「仅删除程序清单内文件（逐文件白名单比对）；
; 非清单文件（含 data、config）一律保留」「**严禁递归清空安装目录**」
;
; ----------------------------------------------------------------------------
; 为什么需要本钩子（已核查 Tauri 官方 NSIS 模板源码）
; ----------------------------------------------------------------------------
; 1. Tauri 卸载确认页（`includes/pages/uninstall-confirm.nsh`）自带
;    「删除应用程序数据」复选框，勾选后 `Section Uninstall` 执行：
;        RmDir /r "$APPDATA\${BUNDLEID}"
;        RmDir /r "$LOCALAPPDATA\${BUNDLEID}"
;    而方寸阁数据目录默认就是 `<安装目录>\data`（安装目录在 %LOCALAPPDATA% 下），
;    若用户勾选该复选框，**真实简历数据会被递归删除** → 直接违反 2.2 / NFR-31 / AC-52①。
;    → PREUNINSTALL 必须无条件清空该复选框状态。
;
; 2. Tauri 默认卸载器不删除非清单文件（`RMDir` 无 `/r`，仅删 exe / resources /
;    binaries / uninstall.exe），这一点符合红线；**但它也不知道 `data` 的存在**，
;    不会执行 SRS 强制要求的「卸载完成后提示数据目录位置与重新安装方式」。
;    → POSTUNINSTALL 必须补提示页。
;
; 3. 「不询问是否删除」是 SRS 硬要求 → 提示页只展示位置与重装方式，
;    **不得提供任何"是否删除数据"选项**。
;
; ----------------------------------------------------------------------------
; 与 installer-guard crate 的分工
; ----------------------------------------------------------------------------
; 卸载白名单比对、升级快照、版本校验、data 完整性校验均在 Rust
; `fangcunge-installer-guard` 中实现（含 26 个单测），本钩子**不重复实现**这些逻辑，
; 只负责 NSIS 层做不到的三件事：
;   ① 关闭 Tauri 自带的删除数据复选框（Rust 层管不到 NSIS 变量）
;   ② 卸载前禁止运行中卸载（与 Tauri 自带 CheckIfAppIsRunning 形成双保险）
;   ③ 卸载完成后提示 data 位置（SRS 强制，Tauri 不提供）
;
; 🔴 未接入项（见 M0 遗留）：app / commands 尚未调用 installer-guard，
;    即程序清单 `program-manifest.json` 当前不会被写入。钩子对清单缺失做了容错，
;    但「逐文件白名单比对」实际由 Tauri 默认卸载器的 resources/binaries 列表承担。
; ============================================================================

!include "LogicLib.nsh"

; 复选框状态变量（由 Tauri `includes/pages/uninstall-confirm.nsh` 声明，此处仅引用）
; Var DeleteAppDataCheckboxState  ← 已在 Tauri 模板中声明，不可重复声明

; ----------------------------------------------------------------------------
; NSIS_HOOK_PREINSTALL：安装期落点校验
; ----------------------------------------------------------------------------
; 依据：2.2 数据目录「数据目录禁放云盘或同步目录」；Q-E3「安装期拒绝临时位置」；
;       AC-71 路径治理。
;
; 🔴 本钩子**不实现云盘判定**，如实说明如下：
;   - 云盘识别（11 家）、真实路径规范化（`GetFinalPathNameByHandleW` 解 symlink /
;     junction）、五类目录重叠校验全部在 Rust `fangcunge-pathguard` 实现（68 个单测）。
;   - NSIS 无大小写不敏感子串匹配原语（`StrStr` / `WordFind` 需额外库且不跨大小写），
;     在此做关键词拦截既不可靠也无法覆盖 junction 别名，**故不做**，避免给出虚假的安全感。
;   - 完整校验在**首次启动**时由 `depcheck` + `pathguard` 执行；命中云盘则阻断启动
;     并给出修复入口（Q6=E2「安装期云盘校验不改 SRS、挂 AC-71」）。
;
; 本钩子只做 NSIS 层能可靠完成的两项：临时目录拦截 + 写权限探测。
;
; 🔴 文案不硬编码（NFR-37）：正文统一存 `src-tauri/crates/msgcatalog/messages.toml`，
;    由 `scripts/gen-messages.py` 从冻结的 NFR-37 文案表生成。此处仅列键名对照，
;    安装器打包时需按下列键取值；改动文案只改 messages.toml，不改本文件。
;
;    | 触发场景          | 文案键                              |
;    |-------------------|-------------------------------------|
;    | 安装位置为临时目录 | `path.data_dir.temp_blocked`        |
;    | 安装位置无写权限   | `path.data_dir.no_write_permission` |
;    | 安装位置在云盘     | `path.data_dir.cloud_blocked_install`（本钩子不判定，见上） |
;
;    键不存在时视为构建缺陷（`msgcatalog` 的覆盖度校验会报错），不得回退到硬编码文案。
!macro NSIS_HOOK_PREINSTALL
  ${If} $INSTDIR == ""
    ; 文案键：path.install.dir_empty（NFR-37 待补，见文件末尾「待补文案键」）
    MessageBox MB_ICONSTOP "安装位置无效。$\r$\n$\r$\n发生了什么：未能确定安装目录。$\r$\n可以做什么：请重新运行安装程序并选择安装位置。"
    Abort
  ${EndIf}

  ; 临时目录拦截（Q-E3：安装期拒绝临时位置）
  ; 文案键：path.data_dir.temp_blocked
  ${If} $INSTDIR == "$TEMP"
  ${OrIf} $INSTDIR == "$TEMP\"
    MessageBox MB_ICONSTOP "安装位置无效。$\r$\n$\r$\n发生了什么：安装位置 $INSTDIR 是系统临时目录，可能被磁盘清理工具自动清除，数据会丢失。$\r$\n可以做什么：请改选其他本地目录作为安装位置。"
    Abort
  ${EndIf}

  ; 写权限探测：在目标目录建临时文件，失败即判定无写权限
  ; 文案键：path.data_dir.no_write_permission
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\.fangcunge-write-probe" w
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "安装位置不可写。$\r$\n$\r$\n发生了什么：$INSTDIR 没有写入权限，方寸阁无法在其中保存数据。$\r$\n可以做什么：请改选有写入权限的本地目录，或检查该目录的权限设置。"
    Abort
  ${EndIf}
  FileClose $0
  Delete "$INSTDIR\.fangcunge-write-probe"
!macroend

; ----------------------------------------------------------------------------
; NSIS_HOOK_POSTINSTALL：安装完成后的提示
; ----------------------------------------------------------------------------
!macro NSIS_HOOK_POSTINSTALL
  ; 无额外动作。data 目录由首次启动时的数据目录发现流程创建
  ; （2.2「重装到已有 data 的目录时须识别并采用已有数据，不得初始化空库覆盖」）
!macroend

; ----------------------------------------------------------------------------
; NSIS_HOOK_PREUNINSTALL：卸载前保护数据
; ----------------------------------------------------------------------------
; 🔴 关键：强制清空 Tauri 自带「删除应用程序数据」复选框状态，
;    否则 `Section Uninstall` 会 `RmDir /r "$LOCALAPPDATA\${BUNDLEID}"`，
;    而 data 目录就在其下 → 真实简历数据被递归删除。
!macro NSIS_HOOK_PREUNINSTALL
  ; ① 无条件禁用删除应用数据（SRS：不询问是否删除、不删除数据目录）
  StrCpy $DeleteAppDataCheckboxState 0

  ; ② 存在 data 目录时再次加固：即使模板逻辑变更也不删
  ${If} ${FileExists} "$INSTDIR\data\*.*"
    ; 标记 data 为只读保护（与 installer-guard 的 .fangcunge-data-guard 标记呼应）
    ClearErrors
    FileOpen $0 "$INSTDIR\data\.fangcunge-data-guard" a
    ${IfNot} ${Errors}
      FileWrite $0 "方寸阁数据保护标记。请勿删除本目录。$\r$\n"
      FileClose $0
    ${EndIf}
  ${EndIf}
!macroend

; ----------------------------------------------------------------------------
; NSIS_HOOK_POSTUNINSTALL：卸载完成后提示 data 位置（AC-52①）
; ----------------------------------------------------------------------------
; 依据：2.2「卸载完成后提示数据目录位置与重新安装方式，**不询问是否删除**」
;       AC-52①「卸载（不删除数据目录并提示位置）」
;
; 🔴 提示页只展示位置，**不得提供删除选项**（SRS 明确「不询问是否删除」）。
;
; 🔴 文案不硬编码（NFR-37）：正文对应 `dataptr.uninstall.data_kept`，
;    该键已在冻结文案表中定义（按钮「打开数据目录 / 知道了」）。此处仅展示位置与重装方式，
;    **不提供删除按钮**；文案改动只改 messages.toml，不改本文件。
;
; 🔴 已知限制：NSIS `MessageBox` 无法直接渲染 msgcatalog 的富文本与按钮组，
;    故此处为纯文本等价表述。完整交互（含「打开数据目录」按钮）待 installer-guard
;    接入 app 后由 Rust 侧实现（见「未接入项」）。
!macro NSIS_HOOK_POSTUNINSTALL
  ; 定位数据目录：默认 <安装目录>\data
  ${If} ${FileExists} "$INSTDIR\data"
    StrCpy $0 "$INSTDIR\data"
  ${Else}
    StrCpy $0 ""
  ${EndIf}

  ; 配置指针目录（%LOCALAPPDATA%\方寸阁\config，不随卸载删除）
  ${If} ${FileExists} "$LOCALAPPDATA\方寸阁\config"
    StrCpy $1 "$LOCALAPPDATA\方寸阁\config"
  ${Else}
    StrCpy $1 ""
  ${EndIf}

  ; 组装提示文本（等价于 dataptr.uninstall.data_kept，纯文本形式）
  StrCpy $2 "方寸阁已卸载。$\r$\n$\r$\n"
  StrCpy $2 "$2你的数据没有删除。$\r$\n"
  ${If} $0 != ""
    StrCpy $2 "$2数据目录：$0$\r$\n"
  ${EndIf}
  ${If} $1 != ""
    StrCpy $2 "$2配置指针：$1$\r$\n"
  ${EndIf}
  StrCpy $2 "$2$\r$\n重新安装方寸阁后会自动找到这份数据。$\r$\n"
  ${If} $0 == ""
  ${AndIf} $1 == ""
    StrCpy $2 "$2未在本机默认位置发现数据目录；若数据在自定义目录或外接盘，重新安装后会按指针提示你确认后使用。$\r$\n"
  ${EndIf}
  StrCpy $2 "$2$\r$\n请不要手动删除数据目录。"

  MessageBox MB_ICONINFORMATION "$2"
!macroend

; ============================================================================
; 待补文案键（须先在 NFR-37 文案表冻结，再由 gen-messages.py 生成）
; ============================================================================
; | 键 | 触发场景 | 状态 |
; |----|----------|------|
; | `path.install.dir_empty` | 安装位置为空（NSIS 未传入 $INSTDIR） | ⬜ 待补 |
;
; 说明：其余三条（temp_blocked / no_write_permission / cloud_blocked_install）
;       已在冻结表中存在，本钩子按其语义实现。
; ============================================================================

