package main

import (
	"fmt"
	"net"
	"os"
	"os/exec"
	"os/signal"
	"strings"
	"syscall"
	"time"
)

const (
	rootDir        = "/srv/ch-rootfs"
	socketPath     = "/tmp/vu-virtiofs-rootfs.sock"
	apiSocketPath  = "/tmp/cloud-hypervisor.sock"
	controlSocket  = "/tmp/hype-control.sock"
	kernelPath     = "./vmlinux-x86_64"
	initrdPath     = "/tmp/initramfs-virtiofs.cpio.gz"
	bridgeName     = "vmbr0"
	bridgeIP       = "10.30.0.1/24"
	tapName        = "tap0"
	tapIP          = "10.30.0.2"
)

func setupBridgeAndNAT() error {
	// Check if bridge exists
	checkBridge := exec.Command("ip", "link", "show", bridgeName)
	if err := checkBridge.Run(); err != nil {
		// Create bridge
		if err := exec.Command("sudo", "ip", "link", "add", bridgeName, "type", "bridge").Run(); err != nil {
			return fmt.Errorf("failed to create bridge: %v", err)
		}
		fmt.Printf("Created bridge %s\n", bridgeName)
	}

	// Check if bridge has the IP address
	checkIP := exec.Command("ip", "addr", "show", bridgeName)
	output, _ := checkIP.Output()
	if !strings.Contains(string(output), bridgeIP) {
		// Add IP address
		if err := exec.Command("sudo", "ip", "addr", "add", bridgeIP, "dev", bridgeName).Run(); err != nil {
			return fmt.Errorf("failed to add IP to bridge: %v", err)
		}
		fmt.Printf("Added IP %s to %s\n", bridgeIP, bridgeName)
	}

	// Ensure bridge is up
	if err := exec.Command("sudo", "ip", "link", "set", bridgeName, "up").Run(); err != nil {
		return fmt.Errorf("failed to bring bridge up: %v", err)
	}

	// Get default network interface for NAT
	routeCmd := exec.Command("ip", "route", "show", "default")
	routeOutput, err := routeCmd.Output()
	if err != nil {
		return fmt.Errorf("failed to get default route: %v", err)
	}

	// Parse default interface (format: "default via X.X.X.X dev <interface>")
	parts := strings.Fields(string(routeOutput))
	var defaultIface string
	for i, part := range parts {
		if part == "dev" && i+1 < len(parts) {
			defaultIface = parts[i+1]
			break
		}
	}

	if defaultIface == "" {
		return fmt.Errorf("could not determine default network interface")
	}

	// Setup iptables NAT rules idempotently
	// Check if POSTROUTING rule exists
	checkNAT := exec.Command("sudo", "iptables", "-t", "nat", "-C", "POSTROUTING", "-s", "10.30.0.0/24", "-o", defaultIface, "-j", "MASQUERADE")
	if err := checkNAT.Run(); err != nil {
		// Rule doesn't exist, add it
		if err := exec.Command("sudo", "iptables", "-t", "nat", "-A", "POSTROUTING", "-s", "10.30.0.0/24", "-o", defaultIface, "-j", "MASQUERADE").Run(); err != nil {
			return fmt.Errorf("failed to add NAT rule: %v", err)
		}
		fmt.Printf("Added NAT rule for %s -> %s\n", bridgeName, defaultIface)
	}

	// Check if FORWARD rule exists for outgoing traffic
	checkForwardOut := exec.Command("sudo", "iptables", "-C", "FORWARD", "-i", bridgeName, "-o", defaultIface, "-j", "ACCEPT")
	if err := checkForwardOut.Run(); err != nil {
		if err := exec.Command("sudo", "iptables", "-A", "FORWARD", "-i", bridgeName, "-o", defaultIface, "-j", "ACCEPT").Run(); err != nil {
			return fmt.Errorf("failed to add FORWARD rule (out): %v", err)
		}
		fmt.Printf("Added FORWARD rule for outgoing traffic\n")
	}

	// Check if FORWARD rule exists for incoming traffic
	checkForwardIn := exec.Command("sudo", "iptables", "-C", "FORWARD", "-i", defaultIface, "-o", bridgeName, "-m", "state", "--state", "RELATED,ESTABLISHED", "-j", "ACCEPT")
	if err := checkForwardIn.Run(); err != nil {
		if err := exec.Command("sudo", "iptables", "-A", "FORWARD", "-i", defaultIface, "-o", bridgeName, "-m", "state", "--state", "RELATED,ESTABLISHED", "-j", "ACCEPT").Run(); err != nil {
			return fmt.Errorf("failed to add FORWARD rule (in): %v", err)
		}
		fmt.Printf("Added FORWARD rule for incoming traffic\n")
	}

	return nil
}

func setupTap() error {
	// Clean up any existing tap interface first
	checkTap := exec.Command("ip", "link", "show", tapName)
	if checkTap.Run() == nil {
		// Tap exists, delete it
		if err := exec.Command("sudo", "ip", "link", "delete", tapName).Run(); err != nil {
			return fmt.Errorf("failed to delete existing tap interface: %v", err)
		}
		fmt.Printf("Deleted existing tap interface %s\n", tapName)
	}

	// Create tap interface
	if err := exec.Command("sudo", "ip", "tuntap", "add", tapName, "mode", "tap").Run(); err != nil {
		return fmt.Errorf("failed to create tap interface: %v", err)
	}
	fmt.Printf("Created tap interface %s\n", tapName)

	// Attach tap to bridge
	if err := exec.Command("sudo", "ip", "link", "set", tapName, "master", bridgeName).Run(); err != nil {
		return fmt.Errorf("failed to attach tap to bridge: %v", err)
	}
	fmt.Printf("Attached %s to %s\n", tapName, bridgeName)

	// Bring tap interface up
	if err := exec.Command("sudo", "ip", "link", "set", tapName, "up").Run(); err != nil {
		return fmt.Errorf("failed to bring tap up: %v", err)
	}

	return nil
}

func stopVM() error {
	// Connect to control socket and send stop signal
	conn, err := net.Dial("unix", controlSocket)
	if err != nil {
		return fmt.Errorf("failed to connect to control socket: %v", err)
	}
	defer conn.Close()

	_, err = conn.Write([]byte("stop"))
	if err != nil {
		return fmt.Errorf("failed to send stop signal: %v", err)
	}

	fmt.Println("VM shutdown signal sent")
	return nil
}

func launchVM() {
	// Setup bridge and NAT
	if err := setupBridgeAndNAT(); err != nil {
		fmt.Fprintf(os.Stderr, "Failed to setup bridge and NAT: %v\n", err)
		os.Exit(1)
	}

	// Setup tap interface
	if err := setupTap(); err != nil {
		fmt.Fprintf(os.Stderr, "Failed to setup tap interface: %v\n", err)
		os.Exit(1)
	}

	// Remove existing sockets if present
	os.Remove(socketPath)
	os.Remove(controlSocket)
	exec.Command("sudo", "rm", "-f", apiSocketPath).Run()

	// Set up control socket
	os.Remove(controlSocket)
	listener, err := net.Listen("unix", controlSocket)
	if err != nil {
		fmt.Fprintf(os.Stderr, "Failed to create control socket: %v\n", err)
		os.Exit(1)
	}
	defer listener.Close()
	defer os.Remove(controlSocket)

	shutdownChan := make(chan bool, 1)

	// Listen for control socket connections
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			buf := make([]byte, 4)
			n, err := conn.Read(buf)
			conn.Close()
			if err == nil && n == 4 && string(buf[:n]) == "stop" {
				shutdownChan <- true
				return
			}
		}
	}()

	// Start virtiofsd
	virtiofsdCmd := exec.Command(
		"sudo", "virtiofsd",
		"--socket-path="+socketPath,
		"--shared-dir="+rootDir,
		"--cache=auto",
		"--sandbox=none",
		"--announce-submounts",
	)
	virtiofsdCmd.Stdout = os.Stdout
	virtiofsdCmd.Stderr = os.Stderr

	if err := virtiofsdCmd.Start(); err != nil {
		fmt.Fprintf(os.Stderr, "Failed to start virtiofsd: %v\n", err)
		os.Exit(1)
	}
	fmt.Printf("Started virtiofsd (PID: %d)\n", virtiofsdCmd.Process.Pid)

	// Give virtiofsd a moment to create the socket
	time.Sleep(500 * time.Millisecond)

	// Start cloud-hypervisor
	chCmd := exec.Command(
		"sudo", "cloud-hypervisor",
		"--api-socket", apiSocketPath,
		"--kernel", kernelPath,
		"--initramfs", initrdPath,
		"--cmdline", "console=ttyS0 rw rootfstype=virtiofs ip="+tapIP+"::10.30.0.1:255.255.255.0::eth0:off",
		"--fs", "tag=rootfs,socket="+socketPath+",num_queues=1,queue_size=1024",
		"--net", "tap="+tapName+",mac=52:54:00:12:34:56",
		"--serial", "tty",
		"--console", "off",
		"--memory", "size=2048M,shared=on",
		"--cpus", "boot=4",
	)
	chCmd.Stdout = os.Stdout
	chCmd.Stderr = os.Stderr
	chCmd.Stdin = os.Stdin

	if err := chCmd.Start(); err != nil {
		fmt.Fprintf(os.Stderr, "Failed to start cloud-hypervisor: %v\n", err)
		virtiofsdCmd.Process.Kill()
		os.Exit(1)
	}
	fmt.Printf("Started cloud-hypervisor (PID: %d)\n", chCmd.Process.Pid)

	// Handle signals for cleanup
	sigChan := make(chan os.Signal, 1)
	signal.Notify(sigChan, syscall.SIGINT, syscall.SIGTERM, syscall.SIGTSTP)

	cleanup := func() {
		fmt.Println("\nShutting down...")
		fmt.Println("Killing cloud-hypervisor...")
		chCmd.Process.Kill()
		fmt.Println("Killing virtiofsd...")
		virtiofsdCmd.Process.Kill()
		fmt.Println("Waiting for cloud-hypervisor to exit...")
		chCmd.Wait()
		fmt.Println("Waiting for virtiofsd to exit...")
		virtiofsdCmd.Wait()
		fmt.Println("Cleaning up tap interface...")
		exec.Command("sudo", "ip", "link", "delete", tapName).Run()
		fmt.Println("Cleanup complete")
	}

	// Wait for shutdown signal from control socket or OS signal
	select {
	case <-shutdownChan:
		fmt.Println("\nReceived shutdown signal from control socket")
		cleanup()
	case <-sigChan:
		fmt.Println("\nReceived OS signal")
		cleanup()
	}
}

func main() {
	if len(os.Args) > 1 {
		switch os.Args[1] {
		case "stop":
			if err := stopVM(); err != nil {
				fmt.Fprintf(os.Stderr, "Failed to stop VM: %v\n", err)
				os.Exit(1)
			}
			return
		case "launch":
			launchVM()
			return
		default:
			fmt.Fprintf(os.Stderr, "Usage: %s [launch|stop]\n", os.Args[0])
			os.Exit(1)
		}
	}

	// Default behavior: launch
	launchVM()
}
