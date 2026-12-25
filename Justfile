# Muak - A minimal, immutable, API-driven operating system.
#
# Prerequisites:
#   - just
#   - rustup
#   - cargo-nextest, cargo-hack, cargo-llvm-cov, cargo-flamegraph, cargo-deny, typos
#   - git, bash, GNU coreutils, GNU grep, jq, sed, tr
#   - podman, or docker with the buildx plugin
#   - qemu-system-x86_64, qemu-img and KVM access (start, e2e)
#   - Linux perf (flame)
# Run `just --list` for available recipes

set shell := ["bash", "-euo", "pipefail", "-c"]
set script-interpreter := ["bash", "-euo", "pipefail"]
set positional-arguments

# ─────────────────────────────────────────────────────────────────────────────
# Configuration
# ─────────────────────────────────────────────────────────────────────────────

# Global settings

registry := env_var_or_default("REGISTRY", "ghcr.io/muak-os")
export tag := env_var_or_default("TAG", "0.0.0-dev")
toolchain := env_var_or_default("TOOLCHAIN", "ghcr.io/muak-os/toolchain@sha256:675909c8c1624c8e85aa9f41cf743b139cd3286c5cfd11515b1e75a88e809275")
signature := env_var_or_default("SIGNATURE", "signature.key")
profile := env_var_or_default("PROFILE", "")
out := `test -f .git && realpath -m "$(git rev-parse --git-common-dir)/../_out" || realpath -m _out`
components := `sed -n 's/^ARG PKG_//p' Dockerfile | tr '[:upper:]' '[:lower:]' | tr '\n' ' '`

# Architecture

[private]
_arch_env := env_var_or_default("ARCH", "x86_64")
arch := if _arch_env == "amd64" { "x86_64" } else if _arch_env == "arm64" { "aarch64" } else { _arch_env }
oci_arch := if arch == "aarch64" { "arm64" } else if arch == "x86_64" { "amd64" } else { arch }

# Rust

rust_image := env_var_or_default("RUST_IMAGE", "ghcr.io/rust-lang/rust:nightly-alpine3.24-2026-11-17@sha256:48f59934c1c7c8bf5279509219bb44a63025b4c38386dca08d73d173d5f9418b")
rustflags := "-C linker=rust-lld -Zunstable-options --jobs-frontend=8" + env_var_or_default("RUSTFLAGS", "")
triple := arch + "-unknown-linux-musl"
target := "--target " + triple
release_dir := "target" / triple / "release"

# Container runtime

container_runtime := env_var_or_default("CONTAINER_RUNTIME", "podman")
build_cmd := if container_runtime == "podman" { "podman build" } else { "docker buildx build" }
pull_arg := if container_runtime == "podman" { "--pull=missing" } else { "" }
push_arg := if container_runtime == "podman" { "" } else { "--push" }
provenance_arg := if container_runtime == "podman" { "" } else { "--provenance=false" }
common_args := "--platform=linux/" + oci_arch + " --progress=" + env_var_or_default("PROGRESS", "auto") + " --build-arg SOURCE_DATE_EPOCH=" + env_var_or_default("SOURCE_DATE_EPOCH", "0") + " --build-arg TOOLCHAIN=" + toolchain + " " + provenance_arg

# Colors

bold := '\e[1m'
cyan := '\e[36m'
green := '\e[32m'
red := '\e[31m'
reset := '\e[0m'

# ─────────────────────────────────────────────────────────────────────────────
# Build
# ─────────────────────────────────────────────────────────────────────────────

# Full local development build (build → installer → sign → catalog → iso)
[group('build')]
dev: (build "--release" "") installer sign catalog (artifacts "iso")
  @printf "{{ green }}Development build complete. Toolchain used: {{ bold }}{{ toolchain }}{{ reset }}\n"

# Build Rust packages with cargo (e.g., just build, just build --release, just build granola)
[group('build')]
[env("RUSTFLAGS", rustflags)]
[arg("release", long="release", value="--release")]
[script]
build release="" *pkgs:
    printf "{{ cyan }}Building Rust packages{{ reset }}\n"
    if [ -n "{{ pkgs }}" ]; then
        for pkg in {{ pkgs }}; do
            CARGO_BUILD_SBOM=true cargo build --locked {{ release }} -Z sbom {{ target }} -p "$pkg"
        done
    else
        CARGO_BUILD_SBOM=true cargo build --locked {{ release }} -Z sbom {{ target }}
    fi

# Build installer image (default uses local binaries, --prod pulls from registry)
[group('build')]
[arg("prod", long="prod", value="true")]
[script]
installer prod="false":
    printf "{{ cyan }}Building installer{{ reset }}\n"
    pkgs="{{ components }}"
    extra=()
    if [ "{{ prod }}" = "false" ]; then
        for pkg in $pkgs; do
            extra+=(--build-context "pkg-$pkg={{ release_dir }}")
        done
    else
        for pkg in $pkgs; do
            extra+=(--build-arg "PKG_${pkg^^}={{ registry }}/pkgs/$pkg:{{ tag }}")
        done
    fi
    extra+=(--build-context "services=services")
    just _build-oci installer Dockerfile "${extra[@]}"
    printf "{{ green }}Installer image built: {{ registry }}/installer:{{ tag }}{{ reset }}\n"

# Build boot artifacts (e.g., just artifact uki iso, just artifact raw)
[group('build')]
[script]
artifacts *types:
    if [ -z "{{ types }}" ]; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} No artifacts specified. Usage: just artifact <type> [type...]\n"
        exit 1
    fi
    printf "{{ cyan }}Building artifacts: {{ types }}{{ reset }}\n"
    mkdir -p {{ out }}
    if [ -n "{{ profile }}" ]; then
        cp "{{ profile }}" "{{ out }}/profile.toml"
    else
        printf '[kernel]\nsource = "muak-os/linux"\n\n[customization]\nextensions = []\n' > "{{ out }}/profile.toml"
    fi
    {{ container_runtime }} run -t --rm --network host \
        -e MUAK_KOCI_CACHE=/out/.cache \
        -v "{{ out }}:/out" \
        {{ toolchain }} \
        /wizard build \
            --profile /out/profile.toml \
            --artifacts {{ types }} \
            --version {{ tag }} \
            --registry {{ registry }} \
            --arch {{ oci_arch }} \
            -o /out

# Release a new version.
[group('build')]
[script]
release version: lint test deny
    arg="{{ version }}"
    next="${arg#v}"

    if [[ "$(git branch --show-current)" != "master" ]]; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} releases happen from master\n"
        exit 1
    fi
    git fetch origin master --tags
    if [[ "$(git rev-parse HEAD)" != "$(git rev-parse origin/master)" ]]; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} master is not in sync with origin\n"
        exit 1
    fi
    if ! git diff --quiet || ! git diff --cached --quiet; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} working tree has uncommitted changes\n"
        exit 1
    fi

    re='^v?(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-0-9A-Za-z.]+)?$'
    if ! [[ "$arg" =~ $re ]]; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} '$arg' is not a release version (vX.Y.Z or vX.Y.Z-suffix)\n"
        exit 1
    fi
    if git rev-parse -q --verify "refs/tags/v$next" > /dev/null; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} tag v$next already exists\n"
        exit 1
    fi

    git tag -s "v$next" -m "v$next"
    git push origin "v$next"
    printf "{{ green }}Release {{ bold }}v$next{{ reset }} {{ green }}tag pushed{{ reset }}\n"

# Compose and publish the local development catalog.
[group('build')]
[script]
catalog *args:
    printf "{{ cyan }}Updating catalog{{ reset }}\n"
    mkdir -p "{{ absolute_path(out) }}/catalog"
    just _kata compose --force --dir /data --release "{{ tag }}" \
        "$@" --set installer=muak-os/muak@installer@{{ tag }}
    just _kata publish --force --release "{{ tag }}" --dir /data --channel stable
    # Drop cached tag manifests for every published catalog kind.
    for kind in "{{ absolute_path(out) }}/catalog"/*; do
        [ -d "$kind" ] || continue
        rm -f "{{ absolute_path(out) }}/.cache/refs/{{ registry }}/$(basename "$kind")/{{ tag }}"
    done
    printf "{{ green }}Catalog published: {{ registry }}/core:{{ tag }}{{ reset }}\n"

# ─────────────────────────────────────────────────────────────────────────────
# OCI Images
# ─────────────────────────────────────────────────────────────────────────────

# Build OCI images (e.g., just oci granola installer cli toolchain)
[group('oci')]
[script]
oci *pkgs:
    if [ "$#" -eq 0 ]; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} No packages specified. Usage: just oci <pkg1> [pkg2...]\n"
        exit 1
    fi
    for pkg in "$@"; do
        case "$pkg" in
            installer) just installer --prod ;;
            cli)      just _build-oci muakctl cli/Dockerfile ;;
            toolchain) just _build-oci toolchain toolchain/Dockerfile ;;
            *)
                dockerfile=""
                for dir in init services toolchain pkgs; do
                    if [ -f "$dir/$pkg/Dockerfile" ]; then
                        dockerfile="$dir/$pkg/Dockerfile"
                        break
                    fi
                done
                if [ -z "$dockerfile" ]; then
                    printf "{{ red }}{{ bold }}Error:{{ reset }} Dockerfile for $pkg not found in init/, services/, toolchain/, or pkgs/\n"
                    exit 1
                fi
                just _build-oci "pkgs/$pkg" "$dockerfile"
                ;;
        esac
    done

# Merge per-platform images into a multi-arch OCI index
[group('oci')]
[script]
merge image *sources:
    image="$1"
    shift
    {{ container_runtime }} run --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        {{ toolchain }} \
        /koci merge \
            --image "{{ registry }}/$image" \
            --tag "$tag" \
            "$@"

# Copy an image from the upstream registry, preserving every digest.
[group('oci')]
[script]
mirror image tag upstream="ghcr.io/muak-os":
    printf "{{ cyan }}Mirroring {{ upstream }}/{{ image }}:{{ tag }} to {{ registry }}/{{ image }}:{{ tag }}{{ reset }}\n"
    {{ container_runtime }} run --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        {{ toolchain }} \
        /koci copy \
            --source "{{ upstream }}/{{ image }}:{{ tag }}" \
            --destination "{{ registry }}/{{ image }}:{{ tag }}"

# Repack a published image's layers into eStargz, in place.
[group('oci')]
[arg("image", long="image")]
repack image=(registry + "/installer:" + tag):
    @printf "{{ cyan }}Repacking OCI image {{ image }}{{ reset }}\n"
    {{ container_runtime }} run -t --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        {{ toolchain }} \
        /koci repack \
            --image "{{ image }}"

# Sign an OCI image in the registry (default to installer image)
[group('oci')]
[arg("image", long="image")]
sign image=(registry + "/installer:" + tag):
    @printf "{{ cyan }}Signing OCI image %s{{ reset }}\n" "$1"
    {{ container_runtime }} run -t --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        -v "{{ absolute_path(signature) }}:/key:ro" \
        {{ toolchain }} \
        /koci sign \
            --image "$1" \
            --key /key \
            --annotation dev.muak.sig

# Extract an OCI image's files with koci
[group('oci')]
[script]
extract image arch=oci_arch output=(out + "/extract"):
    mkdir -p "{{ output }}"
    {{ container_runtime }} run --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        -v "{{ absolute_path(output) }}:/out" \
        {{ toolchain }} \
        /koci pull \
            --image "{{ image }}" \
            --arch "{{ arch }}" \
            --output /out
    printf "{{ green }}Extracted {{ image }} ({{ arch }}) to {{ output }}{{ reset }}\n"

# ─────────────────────────────────────────────────────────────────────────────
# Testing
# ─────────────────────────────────────────────────────────────────────────────

# Apply rustfmt changes.
[group('test')]
[env("RUSTFLAGS", rustflags)]
format:
    @printf "{{ cyan }}Formatting{{ reset }}\n"
    cargo fmt --all

# Check formatting and run clippy (e.g., just lint or just lint yuki koci).
[group('test')]
[env("RUSTFLAGS", rustflags)]
[script]
lint *pkgs:
    printf "{{ cyan }}Checking formatting{{ reset }}\n"
    cargo fmt --all -- --check
    printf "{{ cyan }}Running clippy{{ reset }}\n"
    if [ -n "{{ pkgs }}" ]; then
        for pkg in {{ pkgs }}; do
            cargo clippy --locked {{ target }} --all-targets -p "$pkg" -- -D warnings
        done
    else
        cargo clippy --locked {{ target }} --workspace --all-targets -- -D warnings
    fi

# Check spelling across the repository.
[group('test')]
spell:
    @printf "{{ cyan }}Checking spelling{{ reset }}\n"
    typos

# Run tests and doctests (e.g., just test or just test yuki koci).
[group('test')]
[env("RUSTFLAGS", rustflags + " -D warnings")]
[script]
test *pkgs:
    printf "{{ cyan }}Running tests{{ reset }}\n"
    printf '[profile.default]\nslow-timeout = { period = "60s", terminate-after = 2 }\n' | install -Dm644 /dev/stdin {{ out }}/nextest.toml
    just _test-run "cargo nextest run --locked {{ target }} --config-file {{ out }}/nextest.toml --no-fail-fast --failure-output immediate-final --final-status-level slow" "Running tests for" {{ pkgs }}
    lib_meta=$(cargo metadata --locked --no-deps --format-version 1 \
        | jq -r '($ARGS.positional) as $s | .packages[] | select(any(.targets[]; .kind[] == "lib") and (if $s == [] then .name != "e2e" else .name | IN($s[]) end)) | "\(.name)\t\(.manifest_path)"' --args {{ pkgs }})
    lib_pkgs=()
    if [ -n "$lib_meta" ]; then
        mapfile -t lib_pkgs <<< "$lib_meta"
    fi
    doc_args=()
    for entry in "${lib_pkgs[@]}"; do
        name=${entry%%$'\t'*}
        dir=$(dirname "${entry#*$'\t'}")
        # Matches doc comments and doc attributes containing backtick fences under <pkg>/src; missing src stays included to stay safe.
        if [ ! -d "$dir/src" ] || grep -rqE '^[[:space:]]*(///|//!|/\*\*|/\*!|\*|#\[doc).*```' "$dir/src"; then
            doc_args+=(-p "$name")
        fi
    done
    if [ ${#doc_args[@]} -gt 0 ]; then
        printf "{{ cyan }}Running doctests{{ reset }}\n"
        cargo test --doc --locked {{ target }} "${doc_args[@]}"
    else
        printf "{{ cyan }}Skipping doctests{{ reset }}\n"
    fi

# Build documentation and deny rustdoc warnings.
[group('test')]
[env("RUSTFLAGS", rustflags)]
[script]
docs:
    printf "{{ cyan }}Building documentation{{ reset }}\n"
    RUSTDOCFLAGS="${RUSTDOCFLAGS:-} -D warnings" cargo doc --locked {{ target }} --workspace --no-deps

# Check dependency policies (e.g., just deny or just deny licenses bans sources).
[group('test')]
deny *checks="advisories bans licenses sources":
    @printf "{{ cyan }}Checking dependencies: {{ checks }}{{ reset }}\n"
    cargo deny --locked --all-features check {{ checks }}

# Check every feature combination compiles (e.g., just features or just features yuki).
[group('test')]
[script]
features *pkgs:
    printf "{{ cyan }}Checking feature matrix{{ reset }}\n"
    just _feature-check "--no-dev-deps" {{ pkgs }}

# Check every feature combination compiles including tests (e.g., just features-test networkd).
[group('test')]
[script]
features-test *pkgs:
    printf "{{ cyan }}Checking feature matrix with tests{{ reset }}\n"
    just _feature-check "--tests" {{ pkgs }}

# Run tests with coverage (e.g., just coverage, just coverage --missing, or just coverage yuki)
[group('test')]
[env("RUSTFLAGS", rustflags)]
[arg("missing", long="missing", value="--show-missing-lines")]
[script]
coverage missing="" *pkgs:
    cargo llvm-cov clean --workspace
    just _test-run "cargo llvm-cov nextest {{ target }} {{ missing }}" "Running tests with coverage for" {{ pkgs }}

# Run E2E tests suite (requires: qemu, built artifacts)
[group('test')]
[env("RUSTFLAGS", rustflags)]
[script]
e2e: (build "--release" "muakctl") _ensure-fw
    printf "{{ cyan }}Running E2E tests{{ reset }}\n"
    MUAK_ARTIFACTS={{ out }} MUAK_CLI=$(realpath "{{ release_dir }}/muakctl") cargo nextest run {{ target }} -E 'package(e2e)' --test-threads 3

# Boot the ISO in QEMU using user-mode networking and a persistent NVMe disk
[group('test')]
[arg("clean", long="reset", value="true")]
[script]
start clean="false": (_require out / "muak.iso" "just dev") _ensure-fw
    if [ "{{ clean }}" = "true" ]; then
        printf "{{ cyan }}Resetting VM state{{ reset }}\n"
        rm -f "/tmp/nvme-disk.img" "/tmp/OVMF_VARS.fd"
    fi

    if [ ! -f "/tmp/nvme-disk.img" ]; then
        printf "{{ cyan }}Creating persistent NVMe disk{{ reset }}\n"
        qemu-img create -f raw "/tmp/nvme-disk.img" 16G >/dev/null
    fi

    if [ ! -f "/tmp/OVMF_VARS.fd" ]; then
        printf "{{ cyan }}Creating persistent OVMF vars{{ reset }}\n"
        cp "{{ out }}/OVMF_VARS.fd" "/tmp/OVMF_VARS.fd"
    fi

    printf "{{ cyan }}Starting QEMU{{ reset }}\n"
    printf "{{ green }}Guest install image:{{ reset }} 10.0.2.2:5000/installer:{{ tag }}\n"
    printf "{{ green }}Guest API:{{ reset }} 127.0.0.1:50051\n"
    printf "{{ green }}Reset VM state:{{ reset }} rm -f /tmp/nvme-disk.img /tmp/OVMF_VARS.fd\n"

    qemu-system-x86_64 \
        -enable-kvm \
        -machine type=q35,accel=kvm \
        -cpu host \
        -m 2G \
        -smp 2 \
        -drive if=pflash,format=raw,readonly=on,file="{{ out }}/OVMF_CODE.secboot.fd" \
        -drive if=pflash,format=raw,file="/tmp/OVMF_VARS.fd" \
        -serial stdio \
        -display none \
        -netdev user,id=net0,hostfwd=tcp:127.0.0.1:50051-:50051 \
        -device virtio-net-pci,netdev=net0 \
        -drive file="{{ out }}/muak.iso",format=raw,media=cdrom,if=none,id=cdrom0,readonly=on \
        -device ide-cd,drive=cdrom0,bootindex=2 \
        -drive file="/tmp/nvme-disk.img",format=raw,if=none,id=nvme0 \
        -device nvme,serial=deadbeef,drive=nvme0,bootindex=1

# Profile a Rust binary with perf and render a CPU flamegraph
[group('test')]
[env("RUSTFLAGS", rustflags)]
[script]
flame pkg *args: _ensure-out
    flame=$(command -v cargo-flamegraph || echo "$HOME/.cargo/bin/cargo-flamegraph")
    [ -x "$flame" ] || { printf "{{ red }}Missing flamegraph. Run: cargo install flamegraph{{ reset }}\n"; exit 1; }
    if [ "$(cat /proc/sys/kernel/perf_event_paranoid)" -gt 1 ]; then
        printf "{{ red }}perf_event_paranoid too high; run once: sudo sysctl -w kernel.perf_event_paranoid=1{{ reset }}\n"
        exit 1
    fi
    if [ "$(cat /proc/sys/kernel/kptr_restrict)" -gt 0 ]; then
        printf "{{ red }}kptr_restrict=$(cat /proc/sys/kernel/kptr_restrict): kernel frames will show as [unknown]; run once as root: sysctl -w kernel.kptr_restrict=0{{ reset }}\n"
    fi
    args=""
    skip_o=false
    for a in {{ args }}; do
        if [ "$skip_o" = "true" ]; then skip_o=false; continue; fi
        case "$a" in
            -o|--output-dir) skip_o=true ;;
            -o?*|--output-dir=*) ;;
            *) args="$args $a" ;;
        esac
    done
    RUSTFLAGS="$RUSTFLAGS -C force-frame-pointers=yes -Clink-arg=--no-rosegment" \
        "$flame" flamegraph {{ target }} --profile profiling --no-inline -c "record -F 997 --call-graph dwarf -o {{ out }}/flame.data" -o {{ out }}/flamegraph.svg -p {{ pkg }} -- $args -o {{ out }}
    printf "{{ green }}Flamegraph written to {{ out }}/flamegraph.svg{{ reset }}\n"

# ─────────────────────────────────────────────────────────────────────────────
# Miscellaneous
# ─────────────────────────────────────────────────────────────────────────────

# Validate SELinux CIL policy
[group('misc')]
[script]
policy:
    printf "{{ cyan }}Checking SELinux policy{{ reset }}\n"
    cil_files=$(find {{ justfile_directory() }}/policy \
        {{ justfile_directory() }}/services \
        {{ justfile_directory() }}/init \
        -name "*.cil" | LC_ALL=c sort | sed 's|{{ justfile_directory() }}|/src|g')
    {{ container_runtime }} run --rm \
        -v {{ justfile_directory() }}:/src:ro \
        {{ toolchain }} \
        /secilc -o /dev/null -f /dev/null ${cil_files}
    printf "{{ green }}SELinux policy is valid{{ reset }}\n"

# Remove all build artifacts
[group('misc')]
clean:
    @printf "{{ cyan }}Cleaning build artifacts{{ reset }}\n"
    cargo clean
    rm -rf {{ out }}
    @printf "{{ green }}Clean complete{{ reset }}\n"

# ─────────────────────────────────────────────────────────────────────────────
# Private Helpers
# ─────────────────────────────────────────────────────────────────────────────

[private]
[env("RUSTFLAGS", rustflags)]
[script]
_feature-check flags *pkgs:
    if [ -n "{{ pkgs }}" ]; then
        for pkg in {{ pkgs }}; do
            extra=""
            case "$pkg" in
                partdev) extra="--exclude-no-default-features" ;;
            esac
            cargo hack check {{ target }} --each-feature {{ flags }} --keep-going $extra -p "$pkg"
        done
    else
        cargo hack check {{ target }} --each-feature {{ flags }} --keep-going \
            --workspace --exclude e2e --exclude partdev
        cargo hack check {{ target }} --each-feature {{ flags }} --keep-going \
            --exclude-no-default-features -p partdev
    fi

[private]
[script]
_kata *args:
    {{ container_runtime }} run --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        -e REGISTRY="{{ registry }}" \
        -v "{{ absolute_path(out) }}/catalog:/data" \
        {{ toolchain }} \
        /kata "${@}"

[private]
[script]
_build-oci name dockerfile *extra:
    name="$1"
    dockerfile="$2"
    shift 2
    image="{{ registry }}/$name:$tag"
    cache_from=$(just _cache-from "$name")
    cache_to=$(just _cache-to "$name")
    printf "{{ cyan }}Building OCI:{{ reset }} %s\n" "$name"
    {{ build_cmd }} {{ common_args }} --build-arg RUST_IMAGE={{ rust_image }} {{ pull_arg }} \
        ${cache_from} ${cache_to} {{ push_arg }} --tag "${image}" "$@" \
        --file "$dockerfile" \
        .
    if [ "{{ container_runtime }}" = "podman" ]; then
        {{ container_runtime }} push "${image}"
    fi
    {{ container_runtime }} run -t --rm --network=host \
        -e KOCI_REGISTRY_USERNAME -e KOCI_REGISTRY_PASSWORD \
        {{ toolchain }} \
        /koci repack \
            --image "${image}"

[private]
[script]
_ensure-fw: _ensure-out
    if [ "{{ arch }}" != "x86_64" ]; then
        printf "{{ red }}{{ bold }}Error:{{ reset }} QEMU helpers currently support only x86_64\n"
        exit 1
    fi

    if [ ! -f "{{ out }}/OVMF_VARS.fd" ] || [ ! -f "{{ out }}/OVMF_CODE.secboot.fd" ]; then
        printf "{{ cyan }}Fetching OVMF firmware files{{ reset }}\n"
        {{ container_runtime }} run --rm --network=host -v {{ out }}:/out {{ rust_image }} sh -c '
        set -euo pipefail
        apk add --no-cache wget libarchive-tools >/dev/null 2>&1
        wget -q -O /tmp/edk2.rpm https://kojipkgs.fedoraproject.org/packages/edk2/20251119/10.fc44/noarch/edk2-ovmf-20251119-10.fc44.noarch.rpm
        bsdtar -xf /tmp/edk2.rpm -C /tmp
        cp /tmp/usr/share/edk2/ovmf/OVMF_VARS.fd /out/OVMF_VARS.fd
        cp /tmp/usr/share/edk2/ovmf/OVMF_CODE.secboot.fd /out/OVMF_CODE.secboot.fd'
        printf "{{ green }}OVMF firmware files ready{{ reset }}\n"
    fi

[private]
_ensure-out:
    @mkdir -p {{ out }}

[private]
_require file hint:
    @test -f {{ file }} || { printf "{{ red }}{{ bold }}Error:{{ reset }} {{ file }} not found. Run {{ green }}{{ hint }}{{ reset }} first\n"; exit 1; }

[private]
[script]
_test-run runner label *pkgs:
    if [ -n "{{ pkgs }}" ]; then
        printf "{{ cyan }}{{ label }} {{ pkgs }}{{ reset }}\n"
        pkg_args=""
        for pkg in {{ pkgs }}; do
            pkg_args="$pkg_args -p $pkg"
        done
        {{ runner }} $pkg_args
    else
        {{ runner }} --workspace --exclude e2e -E 'not package(e2e)'
    fi

[private]
_cache-from name:
    @if [ "{{ env_var_or_default("GITHUB_ACTIONS", "false") }}" = "true" ]; then printf '%s' "--cache-from=type=registry,ref={{ registry }}/$1:buildcache-{{ oci_arch }}"; fi

[private]
_cache-to name:
    @if [ "{{ env_var_or_default("GITHUB_ACTIONS", "false") }}" = "true" ]; then printf '%s' "--cache-to=type=registry,ref={{ registry }}/$1:buildcache-{{ oci_arch }},mode=max"; fi
