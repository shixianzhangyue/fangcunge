#!/usr/bin/env python3
"""从冻结的 NFR-37 文案表生成 messages.toml。

依据：
- SRS NFR-37「实现时提示文案不得硬编码散落」
- SRS NFR-20「报错提示包含"发生了什么 + 可以做什么"，禁止只报错误码」
- 方寸阁_NFR-37提示文案表_V1.0.md（已冻结）

用法：
    python scripts/gen-messages.py
"""

from __future__ import annotations

import io
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "方寸阁_NFR-37提示文案表_V1.0.md"
DST = ROOT / "src-tauri" / "crates" / "msgcatalog" / "messages.toml"

# NFR-37 要求的覆盖清单（CI 校验用）
REQUIRED_IMPORT_FAILURES = [
    "unsupported_format", "encrypted", "corrupted", "ocr_no_text",
    "timeout", "decompress_overflow", "nesting_overflow",
    "pixel_overflow", "source_unavailable",
]
REQUIRED_RESULT_STATUSES = [
    "success", "failed", "duplicate", "suspected_duplicate",
    "pending_auth", "auth_failed", "data_missing", "expired_undecided",
]

# 变量白名单（文案表 §0.3）
ALLOWED_VARS = {
    "file_name", "file_path", "count", "dir", "limit", "field",
    "stage_from", "stage_to", "job_from", "job_to", "days", "version",
    "size", "pct", "reason", "status", "value", "talent", "account",
    "folder", "site", "minutes", "n", "window",
    "time", "total", "task_id",
}

# 禁用词（AC-60、AC-53、DEP-05、单人使用）
#
# 注意：仅禁止"提供该能力"的表述。明确声明"不提供"的澄清文案是允许的，
# 例如「方寸阁不内置 QS 排名数据」「方寸阁不按访问热度迁移原件」。
FORBIDDEN_WORDS = ["评估", "评价", "评分", "归档", "QS 排名", "联系管理员"]

# 允许的澄清表述前缀（声明"不提供"某能力）
NEGATION_MARKERS = ["不内置", "不提供", "不按", "不存在", "无 ", "不得", "禁止", "不会"]

# 级别合法值
VALID_LEVELS = {"error", "warning", "info", "success"}

# 必须含两段结构的级别
MUST_HAVE_TWO_PARTS = {"error", "warning"}


def esc(s: str) -> str:
    """TOML 字符串转义。"""
    return (
        s.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\n", "\\n")
        .replace("\r", "")
        .replace("\t", "\\t")
    )


def parse() -> list[dict]:
    doc = io.open(SRC, encoding="utf-8").read()
    entries: list[dict] = []
    section = ""
    for line in doc.splitlines():
        if line.startswith(("## ", "### ")):
            section = line.lstrip("#").strip()
            continue
        if not line.startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 5:
            continue
        m = re.match(r"^`([a-z][a-z0-9_.]*)`$", cells[0])
        if not m:
            continue
        key = m.group(1)
        trigger, text, buttons, level = cells[1], cells[2], cells[3], cells[4]
        if text.startswith("见 `"):
            continue  # 引用其他键，不重复定义
        entries.append(
            {
                "key": key,
                "section": section,
                "trigger": trigger,
                "text": text,
                "buttons": buttons,
                "level": level,
            }
        )
    return entries


def validate(entries: list[dict]) -> list[str]:
    errs: list[str] = []
    keys = [e["key"] for e in entries]

    # 键唯一
    for k in sorted({k for k in keys if keys.count(k) > 1}):
        errs.append(f"重复键：{k}")

    for e in entries:
        k = e["key"]
        # 级别合法
        if e["level"] not in VALID_LEVELS:
            errs.append(f"{k}：级别非法 '{e['level']}'")

        # 两段结构
        if e["level"] in MUST_HAVE_TWO_PARTS:
            if "发生了什么" not in e["text"] or "可以做什么" not in e["text"]:
                # 允许清单行模板等结构化条目例外
                if k != "import.fail_list.item":
                    errs.append(f"{k}：{e['level']} 级必须含「发生了什么 + 可以做什么」")

        # 变量白名单
        for v in re.findall(r"\{(\w+)\}", e["text"]):
            if v not in ALLOWED_VARS:
                errs.append(f"{k}：变量 {{{v}}} 不在白名单内")

        # 禁用词：仅当**未**伴随否定表述时才判定违规
        # （「不内置 QS 排名数据」是必要澄清，不算违规）
        if "CI" not in e["trigger"]:
            for w in FORBIDDEN_WORDS:
                if w in e["text"]:
                    negated = any(m in e["text"] for m in NEGATION_MARKERS)
                    if not negated:
                        errs.append(f"{k}：文案含禁用词「{w}」且无否定表述")

    # 覆盖度：九类导入失败
    for name in REQUIRED_IMPORT_FAILURES:
        if f"import.fail.{name}" not in keys:
            errs.append(f"缺九类导入失败文案：import.fail.{name}")

    # 覆盖度：邮箱/插件八类结果状态
    #
    # 注意：pending_auth / auth_failed 在文案表中以「见 xxx」引用形式存在
    # （分别指向 email.auth.pending / email.auth.failed 与 plugin.pair.*），
    # 解析时跳过引用行，故此处校验其**被引用的目标键**存在。
    REFERENCE_TARGETS = {
        "email.result.pending_auth": ["email.auth.pending"],
        "email.result.auth_failed": ["email.auth.failed"],
        "plugin.result.pending_auth": ["plugin.pair.pending"],
        "plugin.result.auth_failed": ["plugin.pair.failed"],
    }
    for name in REQUIRED_RESULT_STATUSES:
        for prefix in ("email.result", "plugin.result"):
            full = f"{prefix}.{name}"
            if full in keys:
                continue
            targets = REFERENCE_TARGETS.get(full)
            if targets and all(t in keys for t in targets):
                continue  # 引用目标存在，视为覆盖
            errs.append(f"缺结果状态文案：{full}")

    return errs


def to_toml(entries: list[dict]) -> str:
    out: list[str] = []
    out.append("# 方寸阁 提示文案表（自动生成，请勿手改）")
    out.append("#")
    out.append(f"# 来源：{SRC.name}（NFR-37 冻结版 V1.0）")
    out.append("# 生成：python scripts/gen-messages.py")
    out.append("#")
    out.append("# 依据：")
    out.append("#   SRS NFR-37「实现时提示文案不得硬编码散落」")
    out.append('#   SRS NFR-20「报错提示包含"发生了什么 + 可以做什么"，禁止只报错误码」')
    out.append("#   SRS AC-60（全局无评价能力）")
    out.append("")
    out.append("[meta]")
    out.append('version = "1.0"')
    out.append('source = "方寸阁_NFR-37提示文案表_V1.0.md"')
    out.append(f"total = {len(entries)}")
    out.append("")

    cur_section = None
    for e in entries:
        if e["section"] != cur_section:
            cur_section = e["section"]
            out.append("")
            out.append(f"# ── {cur_section} ──")
        out.append("")
        # 键含点号，必须加引号，否则 TOML 会解析为嵌套表
        out.append(f'[messages."{e["key"]}"]')
        out.append(f'trigger = "{esc(e["trigger"])}"')
        out.append(f'text = "{esc(e["text"])}"')
        out.append(f'buttons = "{esc(e["buttons"])}"')
        out.append(f'level = "{e["level"]}"')
        out.append(f'section = "{esc(e["section"])}"')

    out.append("")
    return "\n".join(out)


def main() -> int:
    entries = parse()
    print(f"解析：{len(entries)} 条")

    errs = validate(entries)
    if errs:
        print(f"\n❌ 校验失败（{len(errs)} 项）：")
        for e in errs:
            print(f"  - {e}")
        return 1

    p0 = sum(1 for e in entries if "P0" in e["section"])
    p1 = sum(1 for e in entries if "P1" in e["section"])
    print(f"✅ 校验通过（P0 段 {p0} 条 / P1 段 {p1} 条）")

    DST.parent.mkdir(parents=True, exist_ok=True)
    io.open(DST, "w", encoding="utf-8").write(to_toml(entries))
    print(f"✅ 已生成：{DST.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
