#!/usr/bin/env bash
# 方寸阁 真实样本简历 · 匿名化与迁移脚本
#
# 用途：把仓库内「样本简历/」中的真实候选人简历
#       ① 匿名化文件名（去除真实姓名）
#       ② 复制到仓库外的私有目录
#       ③ 生成哈希清单（不含 PII）
#
# 依据：SRS 1.5 参考资料 3《个人信息保护法》；2.3 第 1 条「明文不出本地」
# 决策：Q-S2b 移出仓库、Q-S2c 文件名匿名化、Q-S2e 由用户本机执行
#
# ⚠️ 本脚本只做「文件名重命名 + 复制 + 哈希」，不读取、不修改、不输出简历正文。
# ⚠️ 请在你自己信任的本机执行；执行前确认目标目录不在云盘/同步目录内。
#
# 用法：
#   bash scripts/anonymize-real-samples.sh <源目录> <目标目录>
# 示例：
#   bash scripts/anonymize-real-samples.sh ./样本简历 "D:/fangcunge-private/real-samples"

set -euo pipefail

SRC="${1:-}"
DST="${2:-}"

if [[ -z "$SRC" || -z "$DST" ]]; then
  echo "用法: bash $0 <源目录> <目标目录>" >&2
  echo "示例: bash $0 ./样本简历 \"D:/fangcunge-private/real-samples\"" >&2
  exit 2
fi

if [[ ! -d "$SRC" ]]; then
  echo "❌ 源目录不存在: $SRC" >&2
  exit 2
fi

# ── 安全检查：目标不得在云盘/同步目录内 ──────────────────────────
DST_ABS="$(cd "$(dirname "$DST")" 2>/dev/null && pwd)/$(basename "$DST")" || DST_ABS="$DST"
CLOUD_HINT=""
for kw in OneDrive Dropbox iCloud 坚果云 百度网盘 Baidu "Google Drive" Nextcloud; do
  if [[ "$DST_ABS" == *"$kw"* ]]; then CLOUD_HINT="$kw"; break; fi
done
if [[ -n "$CLOUD_HINT" ]]; then
  echo "❌ 目标目录疑似位于云盘/同步目录（含 '$CLOUD_HINT'）: $DST_ABS" >&2
  echo "   依据 SRS 2.3 第 11 条，真实简历不得放入云盘或同步目录。" >&2
  exit 3
fi

mkdir -p "$DST"
echo "源目录:   $SRC"
echo "目标目录: $DST"
echo ""

# ── 1. 收集并按哈希去重 ─────────────────────────────────────────
declare -A SEEN
declare -a ITEMS

while IFS= read -r -d '' f; do
  h="$(sha256sum "$f" | cut -d' ' -f1)"
  if [[ -n "${SEEN[$h]:-}" ]]; then
    echo "⏭  跳过重复: $(basename "$f")  (同 ${SEEN[$h]})"
    continue
  fi
  idx=$(( ${#ITEMS[@]} + 1 ))
  name="$(printf 'sample-%02d.pdf' "$idx")"
  SEEN[$h]="$name"
  ITEMS+=("$f|$h|$name")
done < <(find "$SRC" -maxdepth 1 -type f -iname '*.pdf' -print0 | sort -z)

if [[ ${#ITEMS[@]} -eq 0 ]]; then
  echo "❌ 源目录中未找到 PDF 文件" >&2
  exit 4
fi

echo ""
echo "唯一文件数: ${#ITEMS[@]}"
echo ""

# ── 2. 复制并匿名化文件名 ───────────────────────────────────────
MANIFEST="$DST/manifest-anon.tsv"
printf 'anon_id\tsize_bytes\tsha256\tpages\n' > "$MANIFEST"

for item in "${ITEMS[@]}"; do
  IFS='|' read -r src sha name <<< "$item"
  cp -p "$src" "$DST/$name"
  size="$(stat -c%s "$src")"
  pages="$(strings "$src" 2>/dev/null | grep -oP '/Count\s+\K\d+' | sort -rn | head -1 || true)"
  printf '%s\t%s\t%s\t%s\n' "$name" "$size" "$sha" "${pages:-unknown}" >> "$MANIFEST"
  echo "✅ $name  ←  $(basename "$src" | sed 's/【[^】]*】//')  (${size} bytes)"
done

echo ""
echo "── 完成 ──────────────────────────────────────────"
echo "匿名文件:  $DST/sample-01.pdf … sample-$(printf '%02d' "${#ITEMS[@]}").pdf"
echo "哈希清单:  $MANIFEST"
echo ""
echo "⚠️  后续事项："
echo "  1. 确认 $DST 不在云盘/同步目录内（上方已做关键字检查，但请人工复核）"
echo "  2. 原始「样本简历/」目录请自行删除或移出仓库"
echo "  3. 本清单不含 PII，可提交到仓库；文件本身不要提交"
echo "  4. 姓名映射（如需）请单独保存在仓库外"
echo ""
echo "📌 仓库内保留的清单见: tests/fixtures/perf-seed/real-samples/README.md"
