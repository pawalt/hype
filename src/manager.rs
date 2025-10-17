use std::{collections::HashMap, net::Ipv4Addr, path::PathBuf};
use tokio_util::sync::CancellationToken;

use anyhow::Result;

use crate::{
    constants::{INITRD_PATH, KERNEL_PATH, ROOT_DIR},
    vm::{launch_vm, VMConfig, VM},
};

pub struct VMManager {
    bridge_addr: String,
    bridge_name: String,
    bridge_network: Ipv4Addr,
    bridge_subnet_start: u32,
    root_token: CancellationToken,
    vms: HashMap<usize, VM>,
    next_vm_id: usize,
}

/// Convert IPv4 address to a MAC address. This is used when we have full
/// control of the network interfaces on a subnet and we want predictable MAC
/// addresses.
///
/// Format: 02:42:XX:XX:XX:XX where XX are the hex octets of the IPv4 address,
/// following Docker's convention.
fn ipv4_to_mac(ip: Ipv4Addr) -> String {
    let octets = ip.octets();
    format!(
        "02:42:{:02x}:{:02x}:{:02x}:{:02x}",
        octets[0], octets[1], octets[2], octets[3]
    )
}

impl VMManager {
    pub fn new(bridge_addr: String, bridge_name: String, root_token: CancellationToken) -> Self {
        // Parse the bridge address to get the network base
        // e.g., "10.30.0.1/24" -> network is 10.30.0.0
        let bridge_ip = bridge_addr.split('/').next().unwrap().parse::<Ipv4Addr>().unwrap();
        let octets = bridge_ip.octets();
        let bridge_network = Ipv4Addr::new(octets[0], octets[1], octets[2], 0);
        let bridge_subnet_start = u32::from(bridge_network) + 2; // Start at .2 (skip .0 and .1 for gateway)

        Self {
            bridge_addr,
            bridge_name,
            bridge_network,
            bridge_subnet_start,
            root_token,
            vms: HashMap::new(),
            next_vm_id: 0,
        }
    }

    fn next_available_vm_id(&mut self) -> usize {
        let id = self.next_vm_id;
        self.next_vm_id += 1;
        id
    }

    fn next_available_ip(&self) -> Ipv4Addr {
        // Find the next available IP by checking which IPs are in use
        let mut used_ips: Vec<u32> = self.vms.values()
            .map(|vm| u32::from(vm.config.ip))
            .collect();
        used_ips.sort();

        // Start from bridge_subnet_start and find the first gap
        let mut candidate = self.bridge_subnet_start;
        for &used_ip in &used_ips {
            if candidate == used_ip {
                candidate += 1;
            } else if candidate < used_ip {
                break;
            }
        }

        Ipv4Addr::from(candidate)
    }

    fn create_vm_config(&self, vm_id: usize, tap_name: String, ip: Ipv4Addr, mac_address: String) -> VMConfig {
        VMConfig {
            vm_id,
            rootfs_path: ROOT_DIR.to_string(),
            ip,
            gateway: self.bridge_addr.split('/').next().unwrap().parse::<Ipv4Addr>().unwrap(),
            kernel_path: KERNEL_PATH.to_string(),
            initrd_path: INITRD_PATH.to_string(),
            bridge_name: self.bridge_name.clone(),
            tap_name,
            mac_address,
            tmp_dir: PathBuf::new(),
        }
    }

    pub async fn launch_vm(&mut self) -> Result<usize> {
        let vm_id = self.next_available_vm_id();
        let ip = self.next_available_ip();
        let tap_name = format!("tap{}", vm_id);
        let mac_address = ipv4_to_mac(ip);

        let config = self.create_vm_config(vm_id, tap_name, ip, mac_address);

        // Create a child token that will be cancelled if the root token is cancelled
        // or if we cancel it individually
        let vm_token = self.root_token.child_token();

        let vm = launch_vm(config, vm_token).await?;
        self.vms.insert(vm_id, vm);

        Ok(vm_id)
    }

    pub async fn stop_vm(&mut self, vm_id: usize) -> Result<()> {
        if let Some(vm) = self.vms.remove(&vm_id) {
            vm.token.cancel();
            vm.join_handle.await?;
            Ok(())
        } else {
            anyhow::bail!("VM {} not found", vm_id)
        }
    }

    pub fn get_serial_socket(&self, vm_id: usize) -> String {
        if let Some(vm) = self.vms.get(&vm_id) {
            vm.config.serial_socket_path().to_string_lossy().to_string()
        } else {
            "ERROR: VM not found".to_string()
        }
    }

    pub async fn stop(&mut self) -> Result<()> {
        // Cancel the root token to signal all VMs to stop
        self.root_token.cancel();

        // Join on all VMs
        for (vm_id, vm) in self.vms.drain() {
            println!("Waiting for VM {} to stop...", vm_id);
            vm.join_handle.await?;
        }

        println!("All VMs stopped");
        Ok(())
    }
}
