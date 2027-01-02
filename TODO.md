# TODO

- Support RISC-V architecture
  - https://github.com/rust-lang/rust/issues/148920
  - https://github.com/llvm/llvm-project/pull/148045
  - https://github.com/MicrosoftDocs/win32/pull/2075

- Remove C compiler from build chain
  - Use `graviola` instead of `ring` (removes support for rpi4, doesn't support RISC-V) or use `rustls-rustcrypto` if we want broader reach
  - Use `rust-backend` in `zstd` (worse perf and still needs a C compiler for x86)

- Switch to `reconcile` approach:
  - Rework all services (except `provisiond`, `apid`, `authd`, and `powerd`) to be executors of `reconciled`
    - network
    - time
    - storage
    - provision (install and update)
    - VMs
  - add admission hooks that validate relationships between resources
  - reference other resources (prevent cycles etc)
  - prevent multi-writer status races
  - allow for default resources when in maintenance mode (seeding)
  - fold controllers so only one external bin and it's the executor and keep core agnostic of resources

- Automatically bump toolchain in all organization on release

- Upgrade `domain/api-http` to HTTP/3 when stable in `hyper`

- Enhance `e2e` tests
  - Support ARM & RISC-V architecture
  - Test true networking with IPv6

- Better logs and errors using opentelemetry
- Increase audit of the system:
  - Allow forwarding kernel logs to external monitoring systems
  - Audit every API call and allow user to review them

- Better `cli`:
  - Fix CLI not saving & polling correct endpoint
  - Create install script for users to easily install the CLI regardless of OS
  - Allow for `muakctl update --overlays` to update overlays files (full reboot instead of kexec?)
  - E2E encryption between CLI and the daemon?
  - Add a way to see performance (CPU/RAM/disk/network)

- Enhance `wizard`:
  - Parallel preflights
  - Rework erofs creation to prevent double pass
  - Deadlock guard for arbitrary eStargz, enforce expected asset order in the demux
  - Allow for easier support of cloud providers like AWS, GCP etc with correct format & codec output.
  - Add SBOM precursor generation for each artifact
  - Add VEX metadata generation for each artifact
  - Bring your own secure boot keys?
  - Parametize secure boot (for easier platform support)

- Enhance `koci`:
  - Support custom HTTP proxy
  - Support for self-signed certificates
  - `koci build` and `koci run` allowing us to replace `docker` and `podman` in our build chain
  - `koci sign` to allow signing on all images

- Support Apple M series processor chips using Asahi Linux kernel patches and m1n1 bootloader

- Orchestrator for multiple node cluster to manage VMs, like Kubernetes but for VMs or like Proxmox VE cluster management
  - WireGuard tunnel? (`tailcat` like)
  - Service accounts based on auth TOFU we have.

- Update firmware with a simple `muakctl update --firmware` command (like `fwupd`)
  - Support for multiple vendors and platforms
  - Support for rollback in case of failure

- Add a web interface for easier management (in a separate product easily installable with a golden image?) style with
  Swiss Web Design (could also manage secure boot key when TPM not supported)
