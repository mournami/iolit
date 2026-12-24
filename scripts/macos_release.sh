#!/usr/bin/env bash
# Called from the release job, with the same checked SHA and signing key.
set -euo pipefail
version=$(node -p 'require("./package.json").version')
repo=$GITHUB_REPOSITORY
zip="Iolit-$version-macos-arm64.zip"
manifest=app-manifest-macos-arm64.json
dir=work/app-macos
mkdir -p "$dir"

publish_update() {
  target/debug/zbuild.exe app-release-macos --dir "$dir" --arch arm64 --version "$version"
  gh release upload app --repo "$repo" --clobber "$dir/$zip"
  gh release upload app --repo "$repo" --clobber "$dir/$manifest"
  for old in $(gh release view app --repo "$repo" --json assets --jq '.assets[].name' \
      | grep -E '^Iolit-.*-macos-.*' | grep -vxF "$zip"); do
    gh release delete-asset app "$old" --repo "$repo" --yes
  done
}

case "$1" in
  preserve)
    # push_mirror.sh replaces the entire mirror branch. Keep the last signed
    # pair intact there as well as in the rolling release. Never re-sign it.
    gh release download app --repo "$repo" --pattern "$manifest" --dir "$dir"
    previous=$(jq -er '.payload | @base64d | fromjson | select(.product == "iolit-macos-arm64") | .app.path' "$dir/$manifest" | tr -d '\r')
    [[ "$previous" =~ ^Iolit-[0-9]+\.[0-9]+\.[0-9]+-macos-arm64\.zip$ ]]
    hash=$(jq -er '.payload | @base64d | fromjson | .app.sha256' "$dir/$manifest" | tr -d '\r')
    [[ "$hash" =~ ^[a-f0-9]{64}$ ]]
    gh release download app --repo "$repo" --pattern "$previous" --dir "$dir"
    printf '%s  %s\n' "$hash" "$dir/$previous" | sha256sum -c -
    ;;
  publish)
    cp "work/public/$zip" "$dir/"
    publish_update
    ;;
  finish)
    # Only complete the latest, still pending release from its original commit.
    tag="v$version"
    test "$(gh api "repos/$repo/releases/latest" --jq .tag_name | tr -d '\r')" = "$tag"
    test "$(gh api "repos/$repo/commits/$tag" --jq .sha | tr -d '\r')" = "$GITHUB_SHA"
    gh release view "$tag" --repo "$repo" --json body --jq .body | tr -d '\r' > work/original-notes.md
    grep -Fxq '<!-- macos-pending -->' work/original-notes.md
    grep -Fxq '<!-- /macos-pending -->' work/original-notes.md
    sed '/^<!-- macos-pending -->$/,/^<!-- \/macos-pending -->$/d' work/original-notes.md > work/notes.md
    printf '\n**macOS Apple Silicon** — скачайте **%s**, распакуйте и перенесите Iolit в «Программы». Нужна macOS 13 или новее. Контрольная сумма находится в %s.sha256.\n' "$zip" "$zip" >> work/notes.md
    # Preserve the other signed channels byte for byte. Fail before publishing
    # if another version has taken their place.
    mkdir -p work/other-platforms
    git fetch --no-tags --depth=1 origin refs/heads/mirror-app
    for name in app-manifest.json "Zapret-Desktop-Setup-$version.exe" \
      app-manifest-linux-x86_64.json "Iolit-$version-linux-x86_64."{tar.gz,deb,rpm}; do
      git show "FETCH_HEAD:$name" > "work/other-platforms/$name"
      test -s "work/other-platforms/$name"
    done
    cp "work/macos-release/$zip" "$dir/"
    test -s "$dir/$zip"
    (cd "$dir" && sha256sum "$zip" > "../$zip.sha256")
    publish_update
    sh scripts/push_mirror.sh mirror-app work/other-platforms/* "$dir/$manifest" "$dir/$zip"
    gh release upload "$tag" --repo "$repo" --clobber "$dir/$zip" "work/$zip.sha256"
    gh release edit "$tag" --repo "$repo" --notes-file work/notes.md
    ;;
  *) exit 2 ;;
esac
