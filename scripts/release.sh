#!/usr/bin/env bash
set -euo pipefail

# ---------------------------------------------------------------------------
# LLM Stats — Release automation
#
# Usage:
#   ./scripts/release.sh              # interactive (asks for version)
#   ./scripts/release.sh 1.2.0        # explicit version
#   ./scripts/release.sh --dry-run    # preview without building
#   ./scripts/release.sh --no-github  # skip GitHub release creation
# ---------------------------------------------------------------------------

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASES_DIR="$ROOT/releases"
MAX_RELEASES_TO_KEEP=3

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

log() { echo -e "${BLUE}[release]${NC} $*"; }
success() { echo -e "${GREEN}[✓]${NC} $*"; }
warn() { echo -e "${YELLOW}[!]${NC} $*"; }
error() { echo -e "${RED}[✗]${NC} $*" >&2; }

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS] [VERSION]

Options:
  --dry-run       Preview what would be done without building
  --no-github     Skip GitHub release creation
  --help          Show this help message

Examples:
  $(basename "$0")              # Interactive version selection
  $(basename "$0") 1.2.0        # Build release for v1.2.0
  $(basename "$0") --dry-run    # Preview only
EOF
    exit 0
}

# ---------------------------------------------------------------------------
# Parse arguments
# ---------------------------------------------------------------------------
DRY_RUN=0
NO_GITHUB=0
EXPLICIT_VERSION=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --dry-run)    DRY_RUN=1; shift ;;
        --no-github)  NO_GITHUB=1; shift ;;
        --help|-h)    usage ;;
        -*)           error "Unknown option: $1"; exit 1 ;;
        *)            EXPLICIT_VERSION="$1"; shift ;;
    esac
done

# ---------------------------------------------------------------------------
# Determine version
# ---------------------------------------------------------------------------
get_version_from_cargo() {
    sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/server/Cargo.toml" | head -n1
}

if [[ -n "$EXPLICIT_VERSION" ]]; then
    VERSION="$EXPLICIT_VERSION"
else
    CURRENT_VERSION=$(get_version_from_cargo)
    echo ""
    echo "Current version in Cargo.toml: $CURRENT_VERSION"
    echo ""
    read -r -p "Enter release version (e.g., 1.2.0): " VERSION

    if [[ -z "$VERSION" ]]; then
        error "Version cannot be empty"
        exit 1
    fi
fi

# Validate version format (semver-like)
if ! [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    error "Invalid version format: $VERSION (expected X.Y.Z)"
    exit 1
fi

TAG="v$VERSION"

log "Release version: $VERSION"
log "Git tag: $TAG"
log "Releases directory: $RELEASES_DIR"

if [[ "$DRY_RUN" -eq 1 ]]; then
    warn "DRY RUN MODE — no files will be created"
fi

# ---------------------------------------------------------------------------
# Pre-flight checks
# ---------------------------------------------------------------------------
preflight_checks() {
    log "Running pre-flight checks..."

    # Check git is clean
    if [[ -n "$(git status --porcelain)" ]]; then
        error "Working directory is not clean. Commit or stash changes first."
        error "Uncommitted changes:"
        git status --porcelain
        exit 1
    fi
    success "Git working directory is clean"

    # Check we're on main branch
    CURRENT_BRANCH=$(git branch --show-current)
    if [[ "$CURRENT_BRANCH" != "main" ]]; then
        warn "You're on branch '$CURRENT_BRANCH', not 'main'"
        read -r -p "Continue anyway? (y/N) " -n 1 REPLY
        echo
        if [[ ! $REPLY =~ ^[Yy]$ ]]; then
            exit 1
        fi
    fi

    # Check required tools
    local required_tools=(git make cargo)
    local tool
    for tool in "${required_tools[@]}"; do
        if ! command -v "$tool" &>/dev/null; then
            error "Required tool '$tool' not found"
            exit 1
        fi
    done
    success "Required tools available"

    # Check Android SDK
    if [[ -z "${ANDROID_HOME:-}" ]]; then
        warn "ANDROID_HOME not set, Android build may fail"
    fi

    # Check if tag already exists
    if git rev-parse "$TAG" &>/dev/null; then
        error "Tag '$TAG' already exists"
        exit 1
    fi
    success "Tag '$TAG' does not exist yet"
}

# ---------------------------------------------------------------------------
# Build server .deb
# ---------------------------------------------------------------------------
build_server_deb() {
    local output_dir="$RELEASES_DIR/$TAG"

    log "Building server .deb package..."

    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] Would run: cd $ROOT && make deb-host"
        return 0
    fi

    mkdir -p "$output_dir"
    cd "$ROOT"

    # Clean old .deb artifacts
    find "$ROOT/server/target" -name "*.deb" -type f -delete 2>/dev/null || true

    # Build
    make deb-host

    # Find the built .deb
    local deb_file
    deb_file=$(find "$ROOT/server/target" -maxdepth 4 -path '*/debian/*.deb' -type f | head -n1)

    if [[ -z "$deb_file" ]]; then
        error "No .deb file found after build"
        exit 1
    fi

    cp "$deb_file" "$output_dir/"
    success "Server .deb: $output_dir/$(basename "$deb_file")"
}

# ---------------------------------------------------------------------------
# Build macOS app
# ---------------------------------------------------------------------------
build_macos_app() {
    local output_dir="$RELEASES_DIR/$TAG"

    log "Building macOS app..."

    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] Would run: cd $ROOT && make macos-app"
        return 0
    fi

    mkdir -p "$output_dir"

    if [[ "$(uname -s)" != "Darwin" ]]; then
        error "macOS app can only be built on macOS"
        exit 1
    fi

    cd "$ROOT"
    make macos-app

    # Create a zip of the app
    local app_path="$ROOT/macos/build/LLM Stats.app"
    if [[ ! -d "$app_path" ]]; then
        error "macOS app not found at $app_path"
        exit 1
    fi

    cd "$ROOT/macos/build"
    rm -f "$output_dir/LLM-Stats-macOS-$VERSION.zip"
    zip -r -q "$output_dir/LLM-Stats-macOS-$VERSION.zip" "LLM Stats.app"
    success "macOS app: $output_dir/LLM-Stats-macOS-$VERSION.zip"
}

# ---------------------------------------------------------------------------
# Build Android APK
# ---------------------------------------------------------------------------
build_android_apk() {
    local output_dir="$RELEASES_DIR/$TAG"

    log "Building Android APK..."

    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] Would run: cd $ROOT/android && ./gradlew :app:assembleRelease"
        return 0
    fi

    mkdir -p "$output_dir"

    cd "$ROOT/android"

    ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}" \
        ./gradlew :app:assembleRelease

    # Only release APKs are valid release assets; never ship a debug build.
    local apk_file
    apk_file=$(find "$ROOT/android/app/build/outputs" \
        -name "app-release*.apk" -type f | sort | head -n1)

    if [[ -z "$apk_file" ]]; then
        error "No release APK found after build"
        error "Signing config is required for a signed release APK (see android/app/build.gradle.kts)."
        exit 1
    fi

    cp "$apk_file" "$output_dir/LLM-Stats-Android-$VERSION.apk"
    success "Android APK: $output_dir/LLM-Stats-Android-$VERSION.apk"
}

# ---------------------------------------------------------------------------
# Generate release notes
# ---------------------------------------------------------------------------
generate_release_notes() {
    local output_dir="$RELEASES_DIR/$TAG"
    local notes_file="$output_dir/RELEASE_NOTES.md"

    log "Generating release notes..."

    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] Would generate release notes from git log"
        return 0
    fi

    # Find previous tag (the release tag does not exist yet at this point)
    local previous_tag
    previous_tag=$(git describe --tags --abbrev=0 HEAD 2>/dev/null || echo "")

    # Generate notes
    {
        echo "# LLM Stats $VERSION"
        echo ""
        echo "Release date: $(date '+%Y-%m-%d')"
        echo ""

        if [[ -n "$previous_tag" ]]; then
            echo "## Changes since $previous_tag"
            echo ""
            git log "$previous_tag..HEAD" --oneline --no-merges
        else
            echo "## Initial release"
            echo ""
            git log --oneline --no-merges | head -20
        fi

        echo ""
        echo "## Assets"
        echo ""
        echo "- Server: \`llm-stats-server_${VERSION}-1_amd64.deb\`"
        echo "- macOS: \`LLM-Stats-macOS-$VERSION.zip\`"
        echo "- Android: \`LLM-Stats-Android-$VERSION.apk\`"
    } > "$notes_file"

    success "Release notes: $notes_file"
    cat "$notes_file"
}

# ---------------------------------------------------------------------------
# Cleanup old releases
# ---------------------------------------------------------------------------
cleanup_old_releases() {
    if [[ ! -d "$RELEASES_DIR" ]]; then
        return 0
    fi

    local release_count
    release_count=$(find "$RELEASES_DIR" -maxdepth 1 -mindepth 1 -type d | wc -l | tr -d ' ')

    if [[ "$release_count" -le "$MAX_RELEASES_TO_KEEP" ]]; then
        log "Only $release_count release(s), no cleanup needed"
        return 0
    fi

    local to_delete=$((release_count - MAX_RELEASES_TO_KEEP))
    warn "Cleaning up $to_delete old release(s) (keeping latest $MAX_RELEASES_TO_KEEP)"

    # Version sort keeps v1.10.0 newer than v1.9.0; oldest entries are deleted.
    local sort_cmd=(sort)
    if sort -V </dev/null &>/dev/null; then
        sort_cmd=(sort -V)
    else
        sort_cmd=(sort -t. -k2,2n -k3,3n -k4,4n)
    fi

    find "$RELEASES_DIR" -maxdepth 1 -mindepth 1 -type d | "${sort_cmd[@]}" | head -n "$to_delete" | \
        while read -r old_release; do
            if [[ "$DRY_RUN" -eq 1 ]]; then
                log "[DRY RUN] Would remove: $(basename "$old_release")"
            else
                log "Removing: $(basename "$old_release")"
                rm -rf "$old_release"
            fi
        done

    success "Cleanup complete"
}

# ---------------------------------------------------------------------------
# Create git tag
# ---------------------------------------------------------------------------
create_tag() {
    log "Creating git tag $TAG..."

    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] Would run: git tag -a $TAG -m 'Release $VERSION'"
        return 0
    fi

    git tag -a "$TAG" -m "Release $VERSION"
    git push origin "$TAG"
    success "Tag $TAG created and pushed"
}

# ---------------------------------------------------------------------------
# Create GitHub release (optional)
# ---------------------------------------------------------------------------
create_github_release() {
    if [[ "$NO_GITHUB" -eq 1 ]]; then
        log "Skipping GitHub release (--no-github)"
        return 0
    fi

    if ! command -v gh &>/dev/null; then
        warn "GitHub CLI (gh) not found, skipping GitHub release"
        return 0
    fi

    local output_dir="$RELEASES_DIR/$TAG"
    local notes_file="$output_dir/RELEASE_NOTES.md"

    log "Creating GitHub release..."

    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] Would create GitHub release with assets"
        return 0
    fi

    # Collect existing assets so a missing platform does not abort the release.
    local assets=()
    local pattern
    for pattern in "$output_dir"/*.deb "$output_dir"/*.zip "$output_dir"/*.apk; do
        if [ -f "$pattern" ]; then
            assets+=("$pattern")
        fi
    done

    gh release create "$TAG" \
        --title "LLM Stats $VERSION" \
        --notes-file "$notes_file" \
        --verify-tag \
        ${assets[@]+"${assets[@]}"}

    success "GitHub release created: https://github.com/markocoric/llm-stats/releases/tag/$TAG"
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------
main() {
    echo ""
    echo "╔════════════════════════════════════════╗"
    echo "║     LLM Stats — Release Builder        ║"
    echo "╚════════════════════════════════════════╝"
    echo ""

    preflight_checks
    build_server_deb
    build_macos_app
    build_android_apk
    generate_release_notes
    cleanup_old_releases
    create_tag
    create_github_release

    echo ""
    success "Release $VERSION complete!"
    echo ""
    echo "Assets location: $RELEASES_DIR/$TAG"
    if [[ "$DRY_RUN" -eq 1 ]]; then
        log "[DRY RUN] No assets were produced"
    else
        ls -lh "$RELEASES_DIR/$TAG"
    fi
    echo ""
}

main "$@"
