#!/usr/bin/env bash
# Create one release after all package checks. Retry only a matching, unpublished
# draft owned by this run, and only when every previously uploaded byte agrees.
set -euo pipefail
[[ $# = 3 ]]
tag=$1 source_sha=$2 assets=$(cd "$3" && pwd)
: "${GITHUB_RUN_ID:?}" "${GITHUB_REPOSITORY:?}"
destination=${FERRITE_RELEASE_REPOSITORY:-$GITHUB_REPOSITORY}
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    : "${GH_TOKEN:?A separate destination requires FERRITE_RELEASE_TOKEN with Contents access there}"
else
    # Use the operator's existing gh login for both the private run and the downloads repository.
    gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID" |
        jq -e --arg sha "$source_sha" '.path == ".github/workflows/release.yml" and .head_sha == $sha
            and .status == "completed" and .conclusion == "success"' >/dev/null || {
                echo "The selected release build must have succeeded at the supplied commit." >&2
                exit 1
            }
fi
[[ "$destination" =~ ^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9._-]+$ ]]
version=${tag#v}
marker="<!-- ferrite-release $source_sha $GITHUB_RUN_ID -->"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
files=(Ferrite-Windows-x86_64.zip Ferrite-macOS-arm64.zip Ferrite-macOS-x86_64.zip Ferrite-Linux-x86_64.tar.gz Ferrite-Studio-Manual.pdf
       Programmers-Guide.html Ferrite-Spectrum-Games.zip BUILD-INFO.json SHA256SUMS)
shopt -s dotglob nullglob
contents=("$assets"/*)
(( ${#contents[@]} == ${#files[@]} )) || { echo "Unexpected contents in release staging." >&2; exit 1; }
for name in "${files[@]}"; do
    [[ -s "$assets/$name" && -f "$assets/$name" && ! -L "$assets/$name" ]] || {
        echo "Missing or invalid release asset: $name" >&2; exit 1;
    }
done
jq -e --arg sha "$source_sha" --arg version "$version" --arg dest "$destination" --arg run "$GITHUB_RUN_ID" \
    '.source_commit == $sha and .version == $version and .release_repository == $dest and (.workflow_run | tostring) == $run' "$assets/BUILD-INFO.json" >/dev/null
(cd "$assets" && sha256sum -c SHA256SUMS)

# Resolve the destination's exact tag, including annotated tag objects. A
# downloads-only repository owns its own history; do not create or move a tag
# there using the private source SHA.
tag_commit() {
    local obj filter='.object | [.type,.sha] | @tsv'
    obj=$(gh api "repos/$destination/git/ref/tags/$tag" --jq "$filter") || return 1
    while [[ ${obj%%$'\t'*} == tag ]]; do
        obj=$(gh api "repos/$destination/git/tags/${obj#*$'\t'}" --jq "$filter") || return 1
    done
    [[ ${obj%%$'\t'*} == commit ]] || { echo "The destination tag must point to a commit." >&2; return 1; }
    printf '%s\n' "${obj#*$'\t'}"
}
dest_sha=$(tag_commit)
if [[ ${destination,,} == "${GITHUB_REPOSITORY,,}" ]]; then
    [[ "$dest_sha" == "$source_sha" ]] || { echo "Source tag changed after the build." >&2; exit 1; }
elif [[ "$dest_sha" == "$source_sha" ]]; then
    echo "The downloads repository needs a tag on its own release commit." >&2; exit 1
fi
release() { gh release "$@" --repo "$destination"; }
existing=$(gh api --paginate --slurp "repos/$destination/releases?per_page=100" |
    jq -c --arg tag "$tag" '[.[][] | select(.tag_name == $tag)]')
options=()
if [[ "$version" == *-* ]]; then options+=(--prerelease --latest=false); fi
case "$(jq length <<< "$existing")" in
    0)
        cat RELEASE-NOTES.md > "$work/notes.md"
        printf '\n%s\n' "$marker" >> "$work/notes.md"
        release create "$tag" --verify-tag --draft "${options[@]}" \
            --title "Ferrite Studio $version" --notes-file "$work/notes.md"
        ;;
    1)
        if ! jq -e --arg marker "$marker" '.[0] | .draft == true and (.body | contains($marker))' \
                <<< "$existing" >/dev/null; then
            echo "A published release or a draft from a different run already owns $tag." >&2
            exit 1
        fi
        ;;
    *) echo "Multiple releases already use $tag." >&2; exit 1 ;;
esac
# A draft release does not have a download URL until published. GitHub's CLI
# downloads using the draft's authenticated asset API endpoint.
mkdir "$work/remote"
remote=$(release view "$tag" --json assets --jq '.assets[].name')
while IFS= read -r name; do
    [[ -n "$name" ]] || continue
    [[ "$name" == "${name##*/}" && -f "$assets/$name" ]] || { echo "Unexpected asset: $name" >&2; exit 1; }
    release download "$tag" --pattern "$name" --dir "$work/remote"
    cmp "$assets/$name" "$work/remote/$name"
done <<< "$remote"
for name in "${files[@]}"; do
    [[ -f "$work/remote/$name" ]] || release upload "$tag" "$assets/$name"
done
# Verify the complete draft by downloading all assets before making it visible.
mkdir "$work/validate"
release download "$tag" --dir "$work/validate"
diff -qr "$assets" "$work/validate"
(cd "$work/validate" && sha256sum -c SHA256SUMS)
[[ "$(tag_commit)" == "$dest_sha" ]] || { echo "The destination tag moved during upload." >&2; exit 1; }
release edit "$tag" --verify-tag --draft=false "${options[@]}"
