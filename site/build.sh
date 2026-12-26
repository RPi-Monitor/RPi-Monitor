#!/usr/bin/env bash
# Assemble the GitHub Pages artifact: homepage at the root, user manual under /manual/,
# developer manual under /developer_manual/, and redirects for the former root-level
# manual page URLs.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manual_dir="${repo_root}/docs/build/html"
developer_manual_dir="${repo_root}/docs/build/developer_html"
output_dir="${repo_root}/_site"

if [[ ! -f "${repo_root}/site/index.html" ]]; then
  echo "Missing site/index.html" >&2
  exit 1
fi

if [[ ! -f "${manual_dir}/index.html" ]]; then
  echo "Missing built user manual. Run: make -C docs html" >&2
  exit 1
fi

if [[ ! -f "${developer_manual_dir}/index.html" ]]; then
  echo "Missing built developer manual. Run: mdbook build docs/developer_manual" >&2
  exit 1
fi

rm -rf "${output_dir}"
mkdir -p "${output_dir}/manual" "${output_dir}/developer_manual"

cp "${repo_root}/site/index.html" "${output_dir}/index.html"
cp "${repo_root}/site/ads.txt" "${output_dir}/ads.txt"
cp -R "${repo_root}/site/assets" "${output_dir}/assets"
cp -R "${manual_dir}/." "${output_dir}/manual/"
cp -R "${developer_manual_dir}/." "${output_dir}/developer_manual/"
rm -f "${output_dir}/developer_manual/book.toml"
touch "${output_dir}/.nojekyll"

for source in "${manual_dir}"/*.html; do
  name="$(basename "${source}")"

  # The new homepage owns the root index, and 404 is not a manual page URL.
  case "${name}" in
    index.html|404.html) continue ;;
  esac

  target="manual/${name}"
  cat > "${output_dir}/${name}" <<EOF
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>RPi-Monitor manual has moved</title>
  <link rel="canonical" href="${target}">
  <meta http-equiv="refresh" content="0; url=${target}">
  <script>
    location.replace('${target}' + location.search + location.hash);
  </script>
</head>
<body>
  <p>The RPi-Monitor manual has moved to <a href="${target}">${target}</a>.</p>
</body>
</html>
EOF
done

echo "Assembled GitHub Pages artifact in ${output_dir}"
