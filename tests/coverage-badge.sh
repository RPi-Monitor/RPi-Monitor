#!/usr/bin/env bash
#
# Generate a simple shields-style SVG coverage badge.
# Usage: coverage-badge.sh LABEL PERCENT OUTPUT.svg
#
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "Usage: $0 LABEL PERCENT OUTPUT.svg" >&2
    exit 1
fi

LABEL="$1"
PERCENT_RAW="$2"
OUTPUT="$3"

# Accept "85", "85.2", or "85.2%"
PERCENT="$(printf '%s' "${PERCENT_RAW}" | tr -d '%' )"
if ! [[ "${PERCENT}" =~ ^[0-9]+([.][0-9]+)?$ ]]; then
    echo "Invalid coverage percentage: ${PERCENT_RAW}" >&2
    exit 1
fi

PERCENT_DISPLAY="$(awk -v p="${PERCENT}" 'BEGIN { printf "%.1f", p + 0 }')"
PERCENT_INT="$(awk -v p="${PERCENT}" 'BEGIN { printf "%d", p + 0 }')"

if (( PERCENT_INT >= 90 )); then
    COLOR="#4c1"
elif (( PERCENT_INT >= 80 )); then
    COLOR="#97ca00"
elif (( PERCENT_INT >= 70 )); then
    COLOR="#a4a61d"
elif (( PERCENT_INT >= 60 )); then
    COLOR="#dfb317"
elif (( PERCENT_INT >= 50 )); then
    COLOR="#fe7d37"
else
    COLOR="#e05d44"
fi

VALUE="${PERCENT_DISPLAY}%"
# Approximate text widths for DejaVu Sans / Verdana at 11px
LABEL_WIDTH=$(( ${#LABEL} * 7 + 12 ))
VALUE_WIDTH=$(( ${#VALUE} * 7 + 12 ))
TOTAL_WIDTH=$(( LABEL_WIDTH + VALUE_WIDTH ))
VALUE_X=$(( LABEL_WIDTH + VALUE_WIDTH / 2 ))

mkdir -p "$(dirname "${OUTPUT}")"

cat > "${OUTPUT}" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" width="${TOTAL_WIDTH}" height="20" role="img" aria-label="${LABEL}: ${VALUE}">
  <title>${LABEL}: ${VALUE}</title>
  <linearGradient id="s" x2="0" y2="100%">
    <stop offset="0" stop-color="#bbb" stop-opacity=".1"/>
    <stop offset="1" stop-opacity=".1"/>
  </linearGradient>
  <clipPath id="r"><rect width="${TOTAL_WIDTH}" height="20" rx="3" fill="#fff"/></clipPath>
  <g clip-path="url(#r)">
    <rect width="${LABEL_WIDTH}" height="20" fill="#555"/>
    <rect x="${LABEL_WIDTH}" width="${VALUE_WIDTH}" height="20" fill="${COLOR}"/>
    <rect width="${TOTAL_WIDTH}" height="20" fill="url(#s)"/>
  </g>
  <g fill="#fff" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11">
    <text x="$(( LABEL_WIDTH / 2 ))" y="15" fill="#010101" fill-opacity=".3">${LABEL}</text>
    <text x="$(( LABEL_WIDTH / 2 ))" y="14">${LABEL}</text>
    <text x="${VALUE_X}" y="15" fill="#010101" fill-opacity=".3">${VALUE}</text>
    <text x="${VALUE_X}" y="14">${VALUE}</text>
  </g>
</svg>
EOF

echo "Wrote ${OUTPUT} (${LABEL}: ${VALUE})"
