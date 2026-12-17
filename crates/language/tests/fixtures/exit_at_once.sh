#!/bin/sh
# Stands in for a language server that cannot start, like a toolchain shim whose component is not installed.
echo "error: Unknown binary 'rust-analyzer' in official toolchain" >&2
exit 1
