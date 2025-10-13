# Agent Development Guide

## Project Overview

This project is a hypervisor management tool written in Rust that uses cloud-hypervisor and virtiofsd to manage VMs.

## Important Assumptions

1. **Root Execution**: The code assumes it runs as root. All commands execute without `sudo` - the binary itself should be run with `sudo`.

2. **Socket Management**: Socket paths are generated in temporary directories, not hardcoded. The only exception is the control socket which uses a constant path.

3. **VMConfig Structure**: All VM configuration (paths, IPs, network settings) is passed through the `VMConfig` struct rather than using constants directly.

## Development Workflow

### Building and Running

```bash
# Check compilation
cargo check

# Build and run (requires root)
make run

# Or manually
cargo build --release
sudo ./target/release/hype launch
```

### Testing Changes

Always run `cargo check` after making changes to ensure the code compiles correctly.

## Architecture

### Key Modules

- **vm.rs**: VM lifecycle management, socket handling, process spawning
- **host.rs**: Bridge and NAT setup for VM networking
- **constants.rs**: Default configuration values
- **util.rs**: Command execution utilities
- **main.rs**: CLI entry point

### VMConfig

The `VMConfig` struct holds all configuration for a VM instance:

```rust
pub struct VMConfig {
    pub vm_id: usize,
    pub rootfs_path: String,
    pub ip: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub kernel_path: String,
    pub initrd_path: String,
    pub bridge_name: String,
    pub tap_name: String,
    pub mac_address: String,
    pub tmp_dir: PathBuf,  // Set by launch_vm()
}
```

### Socket Paths

Sockets are placed in the temporary directory (`tmp_dir`) and named consistently:
- `virtiofs.sock` - virtiofsd socket
- `cloud-hypervisor.sock` - cloud-hypervisor API socket
- Control socket is at `/tmp/hype-control.sock` (global constant)

## Common Tasks

### Adding New Configuration Options

1. Add the field to `VMConfig` in `vm.rs`
2. Update `main.rs` to populate the new field
3. Thread the config value through relevant functions
4. Run `cargo check` to verify

### Modifying Network Setup

Network configuration is in `host.rs`. The bridge and NAT rules are set up idempotently.

### Changing VM Launch Parameters

VM launch parameters are in `start_cloud_hypervisor()` and `start_virtiofsd()` in `vm.rs`.

## Code Style

- Prefer `run_command()` over direct command execution
- Use `tokio::fs` for file operations (we run as root)
- Pass config by reference where possible
- Use `PathBuf` for paths, convert with `.to_string_lossy()` when needed
