# Sourced by the Forge scripts.

# The Rust target triple of this machine, for the hosts that Forge is evaluated on; anything else is printed as `system-machine`,
# which no list contains.
host_target() {
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) echo aarch64-apple-darwin ;;
    Linux-x86_64) echo x86_64-unknown-linux-gnu ;;
    Linux-aarch64 | Linux-arm64) echo aarch64-unknown-linux-gnu ;;
    *) echo "$(uname -s)-$(uname -m)" ;;
  esac
}
