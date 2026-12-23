#!/usr/bin/env bash
# Points the beta channel at the newer of the newest beta and the newest stable release:
# writes their `latest.json` as `beta.json` to the fixed pre-release `update-channel`
# (created when missing). Run by the release workflows; needs gh with GH_TOKEN and node.
# Betas are numbered X.Y.Z-N (the MSI installer only takes numbers after the dash).
set -euo pipefail
REPO="${GITHUB_REPOSITORY:?}"
CHANNEL=update-channel
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

beta_tag=$(gh release list -R "$REPO" --limit 100 --json tagName,isPrerelease,isDraft \
  --jq "[.[] | select(.isPrerelease and (.isDraft | not) and .tagName != \"$CHANNEL\")][0].tagName // empty")
stable_tag=$(gh release view -R "$REPO" --json tagName --jq .tagName 2>/dev/null || true)
echo "newest beta: ${beta_tag:-none}, newest stable: ${stable_tag:-none}"

files=()
for tag in $beta_tag $stable_tag; do
  mkdir -p "$tmp/$tag"
  if gh release download "$tag" -R "$REPO" -p latest.json -D "$tmp/$tag"; then
    files+=("$tmp/$tag/latest.json")
  else
    echo "no latest.json in $tag"
  fi
done
if [ ${#files[@]} -eq 0 ]; then
  echo "nothing to publish"; exit 0
fi

node - "$tmp/beta.json" "${files[@]}" <<'JS'
const fs = require("fs");
const [out, ...inputs] = process.argv.slice(2);
// [major, minor, patch, beta number]; a release without a number is newer than its betas.
const key = (v) => {
  const [core, pre] = v.replace(/^v/, "").split("-");
  return [...core.split(".").map(Number), pre === undefined ? Infinity : Number(pre)];
};
const newer = (a, b) => {
  const ka = key(a.version), kb = key(b.version);
  for (let i = 0; i < 4; i++) if (ka[i] !== kb[i]) return ka[i] > kb[i] ? a : b;
  return a;
};
const best = inputs.map((f) => JSON.parse(fs.readFileSync(f, "utf8"))).reduce(newer);
fs.writeFileSync(out, JSON.stringify(best, null, 2));
console.log(`beta channel -> ${best.version}`);
JS

if ! gh release view "$CHANNEL" -R "$REPO" >/dev/null 2>&1; then
  gh release create "$CHANNEL" -R "$REPO" --prerelease --target main --title "Update channel (beta)" \
    --notes "Technical release for the in-app beta channel: beta.json points at the newest beta or stable version. Nothing to download here."
fi
gh release upload "$CHANNEL" -R "$REPO" "$tmp/beta.json" --clobber
