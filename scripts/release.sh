#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: ./scripts/release.sh <patch|minor|VERSION> [--push] [--dry-run]

Prepare a pre-1.0 (0.x.y) or semver release by bumping Cargo.toml + Cargo.lock
(when needed), creating a release commit, and creating an annotated vX.Y.Z tag.
Pushing the tag triggers .github/workflows/release.yml to build and publish the
GitHub Release.

Arguments:
  patch       Bump 0.x.y -> 0.x.(y+1)
  minor       Bump 0.x.y -> 0.(x+1).0
  VERSION     Explicit semver version (e.g. 0.1.0, v0.2.0, 0.2.0-rc.1)

Options:
  --push      Push the current branch and new tag to origin
  --dry-run   Print planned actions without modifying files, commits, or tags
  -h, --help  Show this help message
EOF
}

TARGET=""
PUSH=0
DRY_RUN=0

for arg in "$@"; do
    case "${arg}" in
        --push)
            PUSH=1
            ;;
        --dry-run)
            DRY_RUN=1
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        -*)
            echo "Unknown option: ${arg}" >&2
            usage >&2
            exit 1
            ;;
        *)
            if [[ -n "${TARGET}" ]]; then
                echo "Unexpected argument: ${arg}" >&2
                usage >&2
                exit 1
            fi
            TARGET="${arg}"
            ;;
    esac
done

if [[ -z "${TARGET}" ]]; then
    usage >&2
    exit 1
fi

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"

CURRENT_VERSION="$(awk '
    /^\[package\]/ { in_pkg = 1; next }
    /^\[/ { in_pkg = 0 }
    in_pkg && /^version[[:space:]]*=/ {
        gsub(/^version[[:space:]]*=[[:space:]]*"/, "")
        gsub(/".*$/, "")
        print
        exit
    }
' Cargo.toml)"

if [[ -z "${CURRENT_VERSION}" ]]; then
    echo "Failed to read package.version from Cargo.toml" >&2
    exit 1
fi

BASE_VERSION="${CURRENT_VERSION%%-*}"
IFS='.' read -r CUR_MAJOR CUR_MINOR CUR_PATCH <<< "${BASE_VERSION}"

case "${TARGET}" in
    patch)
        NEW_VERSION="${CUR_MAJOR}.${CUR_MINOR}.$((CUR_PATCH + 1))"
        ;;
    minor)
        NEW_VERSION="${CUR_MAJOR}.$((CUR_MINOR + 1)).0"
        ;;
    *)
        NEW_VERSION="${TARGET#v}"
        ;;
esac

if [[ ! "${NEW_VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
    echo "Invalid semver version: ${NEW_VERSION} (expected e.g. 0.1.0 or 0.2.0-rc.1)" >&2
    exit 1
fi

TAG="v${NEW_VERSION}"
BRANCH="$(git rev-parse --abbrev-ref HEAD)"

if [[ "${DRY_RUN}" -eq 0 ]]; then
    if [[ -n "$(git status --porcelain)" ]]; then
        echo "Working tree is not clean. Commit or stash changes before releasing." >&2
        exit 1
    fi
fi

if git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null; then
    echo "Tag ${TAG} already exists locally." >&2
    exit 1
fi

echo "==> Current version: ${CURRENT_VERSION}"
echo "==> Target release:  ${TAG} (branch: ${BRANCH})"

NEEDS_BUMP=0
if [[ "${NEW_VERSION}" != "${CURRENT_VERSION}" ]]; then
    NEEDS_BUMP=1
fi

if [[ "${DRY_RUN}" -eq 1 ]]; then
    if [[ "${NEEDS_BUMP}" -eq 1 ]]; then
        echo "[dry-run] Update Cargo.toml and Cargo.lock: ${CURRENT_VERSION} -> ${NEW_VERSION}"
        echo "[dry-run] git commit -m \"chore(release): ${TAG}\""
    else
        echo "[dry-run] Cargo.toml is already at ${NEW_VERSION}; no version bump commit needed"
    fi
    echo "[dry-run] git tag -a \"${TAG}\" -m \"Release ${TAG}\""
    if [[ "${PUSH}" -eq 1 ]]; then
        echo "[dry-run] git push origin \"${BRANCH}\" \"${TAG}\""
    else
        echo "[dry-run] Next step: git push origin \"${BRANCH}\" \"${TAG}\""
    fi
    exit 0
fi

if [[ "${NEEDS_BUMP}" -eq 1 ]]; then
    TMP_TOML="$(mktemp)"
    TMP_LOCK="$(mktemp)"
    trap 'rm -f "${TMP_TOML}" "${TMP_LOCK}"' EXIT

    awk -v new_ver="${NEW_VERSION}" '
        /^\[package\]/ { in_pkg = 1 }
        /^\[/ && !/^\[package\]/ { in_pkg = 0 }
        in_pkg && !done && /^version[[:space:]]*=/ {
            print "version = \"" new_ver "\""
            done = 1
            next
        }
        { print }
    ' Cargo.toml > "${TMP_TOML}"
    mv "${TMP_TOML}" Cargo.toml

    awk -v new_ver="${NEW_VERSION}" '
        /^\[\[package\]\]/ { in_pkg = 1; is_shipdeck = 0 }
        in_pkg && /^name = "shipdeck"$/ { is_shipdeck = 1 }
        in_pkg && is_shipdeck && /^version = "/ {
            print "version = \"" new_ver "\""
            is_shipdeck = 0
            next
        }
        { print }
    ' Cargo.lock > "${TMP_LOCK}"
    mv "${TMP_LOCK}" Cargo.lock

    git add Cargo.toml Cargo.lock
    git commit -m "chore(release): ${TAG}"
fi

git tag -a "${TAG}" -m "Release ${TAG}"
echo "==> Created tag ${TAG}"

if [[ "${PUSH}" -eq 1 ]]; then
    echo "==> Pushing ${BRANCH} and ${TAG} to origin..."
    git push origin "${BRANCH}" "${TAG}"
    echo "==> Pushed! GitHub Actions will now build and publish Release ${TAG}."
else
    echo ""
    echo "Ready to publish! Run:"
    echo "  git push origin ${BRANCH} ${TAG}"
fi
