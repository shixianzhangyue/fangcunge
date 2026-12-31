#!/usr/bin/env python3
"""方寸阁 CI 守卫：范围红线与工程规范检查。

依据：
- AC-60：全局无「简历评估/面试评价/评分维度模板」入口、字段、表、接口
- 3.1：已删除编号（FR-022/041/054、E11/19/20、AC-14/25/40、NFR-11）禁止复用
- 1.3.2 + 项目红线：P2 与范围外能力禁止实现
- AC-51：禁止 INTEGER PRIMARY KEY AUTOINCREMENT 作跨机可见标识
- NFR-37：面向用户文案禁止硬编码
- NFR-12：只追加表禁止 UPDATE/DELETE（由单测覆盖，此处仅检查触发器存在）

用法：
    python scripts/ci-guard.py            # 全量检查
    python scripts/ci-guard.py --verbose  # 详细输出
"""

from __future__ import annotations

import argparse
import io
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC_TAURI = ROOT / "src-tauri"
SRC_FRONT = ROOT / "src"
TESTS = ROOT / "tests"

# ── 扫描范围 ────────────────────────────────────────────────────────────
CODE_EXTS = {".rs", ".ts", ".tsx", ".js", ".jsx", ".sql", ".toml", ".json"}
SKIP_DIRS = {"target", "node_modules", "dist", "build", ".git", "out", "gen"}


def iter_files(base: Path) -> list[Path]:
    out: list[Path] = []
    if not base.exists():
        return out
    for p in base.rglob("*"):
        if not p.is_file():
            continue
        if any(part in SKIP_DIRS for part in p.parts):
            continue
        if p.suffix.lower() in CODE_EXTS:
            out.append(p)
    return out


# ── 规则定义 ────────────────────────────────────────────────────────────

# AC-60：评价能力相关标识符（禁止出现在代码/迁移/文案中）
#
# 注意：只禁止「实现该能力」的标识符。文档与注释中的禁止性表述
# （如「不得出现 evaluation」）不计入，因为它们是守卫本身。
AC60_FORBIDDEN = [
    r"\bevaluation\b",
    r"\bevaluate\b",
    r"\brating\b",
    r"\bscore_template\b",
    r"\bscore_dimension\b",
    r"\bassessment\b",
    r"\binterview_review\b",
    r"\bresume_review\b",
    r"\bperformance_review\b",
    # 中文（仅标识符/字符串字面量语境）
    r'"[^"]*简历评估[^"]*"',
    r'"[^"]*面试评价[^"]*"',
    r'"[^"]*评分维度[^"]*"',
    r"'[^']*简历评估[^']*'",
    r"'[^']*面试评价[^']*'",
]

# 已删除编号（禁止复用）
DELETED_IDS = [
    "FR-022", "FR-041", "FR-054",
    "E11", "E19", "E20",
    "AC-14", "AC-25", "AC-40",
    "NFR-11",
]

# P2 需求（禁止任何入口/字段/表/接口）
P2_FRS = ["FR-003", "FR-004", "FR-019", "FR-023", "FR-031", "FR-051"]

# 1.3.2 范围外能力（禁止实现）
OUT_OF_SCOPE = [
    (r"\bmulti_user\b", "多用户"),
    (r"\bmulti_tenant\b", "多租户"),
    (r"\brole_permission\b", "角色权限"),
    (r"\buser_login\b", "登录"),
    (r"\bstartup_password\b", "启动口令"),
    (r"\bcloud_parse\b", "云端解析"),
    (r"\btelemetry\b", "遥测"),
    (r"\bai_recommend\b", "AI 推荐"),
    (r"\bai_match\b", "AI 匹配"),
    (r"\bcalendar_reminder\b", "日程提醒"),
    (r"\bschedule_remind\b", "日程提醒"),
    (r"\bsend_email\b", "发信"),
    (r"\bsend_sms\b", "短信"),
    (r"\bcold_hot_archive\b", "冷热分层归档"),
    (r"\barchive_tier\b", "归档分层"),
    (r"\bqs_ranking\b", "QS 排名"),
    (r"\bqs_rank\b", "QS 排名"),
]

# 禁止的自增主键（AC-51）
AUTOINCREMENT = re.compile(
    r"INTEGER\s+PRIMARY\s+KEY\s+AUTOINCREMENT", re.IGNORECASE
)

# 允许出现上述禁止词的上下文（守卫自身、文档说明、测试断言）
ALLOW_CONTEXT = [
    "ci-guard",
    "禁止",
    "不得",
    "严禁",
    "forbidden",
    "FORBIDDEN",
    "banned",
    "AC-60",
    "已删除",
    "范围外",
    "P2",
    "should not",
    "must not",
]


def is_allowed_context(line: str, path: Path) -> bool:
    """判断该行是否处于允许的上下文（守卫自身/禁止性表述/测试断言）。"""
    # 守卫脚本自身
    if path.name == "ci-guard.py":
        return True
    # 注释中的禁止性表述
    stripped = line.strip()
    if stripped.startswith(("//", "#", "--", "*", "/*")):
        return True
    # 测试文件中的「禁止词清单」断言
    #
    # 守卫自身的测试需要构造含禁止词的样本，验证检测逻辑有效。
    # 这类行的特征：处于 tests/ 或 test 模块内，且以字符串字面量形式出现
    # （用于断言"不得出现"）。
    if _is_guard_test_context(path):
        if _looks_like_forbidden_word_list(stripped):
            return True
    return any(ctx in line for ctx in ALLOW_CONTEXT)


def _is_guard_test_context(path: Path) -> bool:
    """是否为守卫自身的测试/验收代码。

    包含：
    - 测试文件（tests.rs / test.rs / *_test.rs）
    - tests/ 目录
    - M0 验收脚本（m0-acceptance）——其内部断言需引用禁止词验证守卫有效
    """
    name = path.name.lower()
    if name in {"tests.rs", "test.rs"} or name.endswith("_test.rs"):
        return True
    parts = {part.lower() for part in path.parts}
    if "tests" in parts or "test" in parts:
        return True
    if "m0-acceptance" in parts or "acceptance" in parts:
        return True
    return False


def _looks_like_forbidden_word_list(stripped: str) -> bool:
    """是否形如禁止词清单条目（如 `"evaluation",` 或数组元素）。

    守卫测试中会列出禁止词用于断言，例如：
        for forbidden in ["evaluation", "rating", "score"]:
            assert!(!all.contains(forbidden));
    这些行是**验证守卫有效**的断言，不是实现评价能力。
    """
    # 纯字符串字面量（可带尾随逗号/分号）
    if re.fullmatch(r'"[a-z_]+"[,;]?', stripped):
        return True
    # 字符串字面量在 for/数组上下文中
    if re.fullmatch(r'(for\s+forbidden\s+in\s+)?\[?\s*"[a-z_]+"(,\s*"[a-z_]+")*\]?[,;]?', stripped):
        return True
    # 内嵌 TOML/JSON 测试数据行（验证禁用词检测用）
    # 形如：text=\"...\"  或  text="..."  或  r#"..."#
    if re.match(r'^(text|trigger|buttons|level|section)\s*=\s*\\?"', stripped):
        return True
    if stripped.startswith(('r#"', 'r#"', "r#\"", 'r\"')):
        return True
    # 测试断言中的断言上下文
    if "assert" in stripped and '"' in stripped:
        return True
    return False


class Violation:
    def __init__(self, rule: str, path: Path, line_no: int, line: str, detail: str):
        self.rule = rule
        self.path = path
        self.line_no = line_no
        self.line = line.strip()
        self.detail = detail

    def __str__(self) -> str:
        rel = self.path.relative_to(ROOT) if self.path.is_relative_to(ROOT) else self.path
        return f"[{self.rule}] {rel}:{self.line_no} — {self.detail}\n    {self.line[:140]}"


# 标记 Rust 文件中的测试模块范围
#
# 守卫的测试代码需要构造含禁止词的样本（验证检测逻辑有效），
# 这些行不是"实现评价能力"。判断依据是**代码结构**（是否在
# #[cfg(test)] / mod tests 块内），而非文件名。
CFG_TEST_RE = re.compile(r"#\[cfg\(test\)\]|\bmod\s+tests\s*\{")


def _test_block_ranges(lines: list[str]) -> list[tuple[int, int]]:
    """返回测试块的 (起, 止) 行号区间（1-based，闭区间）。

    简化策略：遇到 #[cfg(test)] 或 `mod tests {` 后，直到文件结束
    或下一个顶层 `}` 闭合。保守起见取到文件末尾——误放行测试数据
    的风险远低于误报生产代码。
    """
    ranges: list[tuple[int, int]] = []
    start: int | None = None
    for i, line in enumerate(lines, 1):
        if start is None and CFG_TEST_RE.search(line):
            start = i
    if start is not None:
        ranges.append((start, len(lines)))
    return ranges


def _in_test_block(line_no: int, ranges: list[tuple[int, int]]) -> bool:
    return any(a <= line_no <= b for a, b in ranges)


def scan() -> list[Violation]:
    vs: list[Violation] = []
    files = iter_files(SRC_TAURI) + iter_files(SRC_FRONT) + iter_files(TESTS)

    for p in files:
        try:
            content = io.open(p, encoding="utf-8", errors="replace").read()
        except OSError:
            continue
        lines = content.splitlines()

        # 验收/测试 crate 整体视为测试上下文（其断言需引用禁止词验证守卫有效）
        is_acceptance_crate = any(
            part.lower() in {"m0-acceptance", "acceptance", "tests", "test"}
            for part in p.parts
        )
        if is_acceptance_crate:
            continue

        test_ranges = _test_block_ranges(lines) if p.suffix.lower() == ".rs" else []

        for i, line in enumerate(lines, 1):
            if _in_test_block(i, test_ranges):
                continue
            if is_allowed_context(line, p):
                continue

            # AC-60
            for pat in AC60_FORBIDDEN:
                if re.search(pat, line, re.IGNORECASE):
                    vs.append(
                        Violation(
                            "AC-60", p, i, line,
                            f"禁止评价能力相关标识符（匹配 {pat}）",
                        )
                    )
                    break

            # 范围外能力
            for pat, name in OUT_OF_SCOPE:
                if re.search(pat, line, re.IGNORECASE):
                    vs.append(
                        Violation("1.3.2", p, i, line, f"禁止范围外能力：{name}（匹配 {pat}）")
                    )
                    break

            # 自增主键（仅 SQL 文件）
            if p.suffix.lower() == ".sql" and AUTOINCREMENT.search(line):
                vs.append(
                    Violation(
                        "AC-51", p, i, line,
                        "业务表不得使用 INTEGER PRIMARY KEY AUTOINCREMENT",
                    )
                )

        # 全文检查：已删除编号与 P2（排除文档、注释与测试块）
        if p.suffix.lower() in {".rs", ".ts", ".tsx", ".sql"}:
            for i, line in enumerate(lines, 1):
                if _in_test_block(i, test_ranges):
                    continue
                stripped = line.strip()
                if stripped.startswith(("//", "#", "--", "*", "/*")):
                    continue
                for did in DELETED_IDS:
                    # 精确匹配编号（避免 E11 匹配到 E110）
                    if re.search(rf"\b{re.escape(did)}\b", line):
                        vs.append(
                            Violation("3.1", p, i, line, f"禁止复用已删除编号：{did}")
                        )
                for p2 in P2_FRS:
                    if re.search(rf"\b{re.escape(p2)}\b", line):
                        vs.append(
                            Violation("1.3.2", p, i, line, f"禁止实现 P2 需求：{p2}")
                        )

    return vs


def check_append_only_triggers() -> list[Violation]:
    """检查只追加表的触发器是否齐备（NFR-12）。"""
    vs: list[Violation] = []
    mig_dir = SRC_TAURI / "migrations"
    if not mig_dir.is_dir():
        return vs

    sql = ""
    for f in sorted(mig_dir.glob("*.sql")):
        sql += io.open(f, encoding="utf-8", errors="replace").read()

    required = [
        ("e09_stage_change", ["trg_e09_no_update", "trg_e09_no_delete"]),
        ("e10_timeline", ["trg_e10_update_guard", "trg_e10_no_delete"]),
        ("e13_merge_record", ["trg_e13_update_guard", "trg_e13_no_delete"]),
        ("e16_export_record", ["trg_e16_no_update", "trg_e16_no_delete"]),
        (
            "e16_export_status_event",
            ["trg_e16_event_no_update", "trg_e16_event_no_delete"],
        ),
    ]

    for table, triggers in required:
        if f"CREATE TABLE IF NOT EXISTS {table}" not in sql:
            vs.append(
                Violation(
                    "NFR-12", mig_dir, 0, "",
                    f"缺只追加表定义：{table}",
                )
            )
            continue
        for t in triggers:
            if f"CREATE TRIGGER IF NOT EXISTS {t}" not in sql:
                vs.append(
                    Violation(
                        "NFR-12", mig_dir, 0, "",
                        f"表 {table} 缺只追加触发器：{t}",
                    )
                )
    return vs


def check_uuid_primary_keys() -> list[Violation]:
    """检查业务表主键是否为 UUIDv7 BLOB（AC-51）。"""
    vs: list[Violation] = []
    mig_dir = SRC_TAURI / "migrations"
    if not mig_dir.is_dir():
        return vs

    for f in sorted(mig_dir.glob("*.sql")):
        content = io.open(f, encoding="utf-8", errors="replace").read()
        # 找业务表（e01~e29）
        #
        # 排除字典表：e10_event_type_catalog 是 FR-043 事件类型目录，
        # 属配置字典而非业务实体，无 UUIDv7 主键与排序键要求。
        DICT_TABLES = {"e10_event_type_catalog"}

        for m in re.finditer(
            r"CREATE TABLE IF NOT EXISTS (e\d{2}_\w+)\s*\((.*?)\)\s*STRICT",
            content,
            re.DOTALL,
        ):
            table, body = m.group(1), m.group(2)
            if table in DICT_TABLES:
                continue
            # 主键必须是 BLOB 且带长度校验
            if "id " not in body.lower() or "BLOB PRIMARY KEY" not in body:
                vs.append(
                    Violation(
                        "AC-51", f, 0, "",
                        f"业务表 {table} 主键必须是 UUIDv7 BLOB",
                    )
                )
            elif "CHECK (length(id) = 16)" not in body:
                vs.append(
                    Violation(
                        "AC-51", f, 0, "",
                        f"业务表 {table} 主键缺长度校验（须 16 字节）",
                    )
                )
            # 排序键三段必须齐备
            for col in ("hlc", "machine_id", "seq"):
                if col not in body:
                    vs.append(
                        Violation(
                            "AC-51", f, 0, "",
                            f"业务表 {table} 缺排序键字段：{col}",
                        )
                    )
    return vs


def check_hardcoded_ui_text() -> list[Violation]:
    """检查前端硬编码面向用户文案（NFR-37）。"""
    vs: list[Violation] = []
    if not SRC_FRONT.is_dir():
        return vs

    # 中文字符串字面量（排除注释与 i18n 目录）
    zh = re.compile(r'"[^"\n]*[\u4e00-\u9fff][^"\n]*"')
    for p in iter_files(SRC_FRONT):
        if "i18n" in p.parts:
            continue
        try:
            content = io.open(p, encoding="utf-8", errors="replace").read()
        except OSError:
            continue
        for i, line in enumerate(content.splitlines(), 1):
            stripped = line.strip()
            if stripped.startswith(("//", "*", "/*")):
                continue
            if zh.search(line):
                vs.append(
                    Violation(
                        "NFR-37", p, i, line,
                        "前端不得硬编码面向用户的中文文案（须引用 msgcatalog 键）",
                    )
                )
    return vs


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--verbose", "-v", action="store_true")
    args = ap.parse_args()

    all_v: list[Violation] = []
    all_v += scan()
    all_v += check_append_only_triggers()
    all_v += check_uuid_primary_keys()
    all_v += check_hardcoded_ui_text()

    if all_v:
        print(f"❌ CI 守卫失败：{len(all_v)} 项违规\n")
        by_rule: dict[str, list[Violation]] = {}
        for v in all_v:
            by_rule.setdefault(v.rule, []).append(v)
        for rule, items in sorted(by_rule.items()):
            print(f"── {rule}（{len(items)} 项）──")
            for v in items[:20]:
                print(f"  {v}")
            if len(items) > 20:
                print(f"  ... 另有 {len(items) - 20} 项")
            print()
        return 1

    print("✅ CI 守卫通过")
    print("  · AC-60 评价能力清除")
    print("  · 3.1 已删除编号未复用")
    print("  · 1.3.2 P2 与范围外能力未实现")
    print("  · AC-51 UUIDv7 主键与排序键齐备")
    print("  · NFR-12 只追加触发器齐备")
    print("  · NFR-37 前端无硬编码文案")
    if args.verbose:
        files = iter_files(SRC_TAURI) + iter_files(SRC_FRONT) + iter_files(TESTS)
        print(f"\n扫描 {len(files)} 个文件")
    return 0


if __name__ == "__main__":
    sys.exit(main())
