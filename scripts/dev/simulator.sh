#!/bin/bash
# Launch the real desktop UI with an isolated project and simulated update services.
set -euo pipefail

project_dir="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$project_dir"
prefix="$(scripts/lib/product.sh env_prefix)"
scratch="$(mktemp -d /tmp/workspace-simulator.XXXXXXXX)"
trap 'rm -rf -- "$scratch"' EXIT

# Seed an editable example without opening any of the user's projects.
mkdir -p "$scratch/data" "$scratch/Sample Project"
printf '# Sample Project\n\nThis project belongs to the simulator.\n' > "$scratch/Sample Project/README.md"
printf '{"projects":[{"path":"%s"}],"active":"%s"}\n' "$scratch/Sample Project" "$scratch/Sample Project" > "$scratch/data/projects.json"

# Use a foreground process so the sample data stays available until the simulator exits.
env "${prefix}_SIMULATOR=1" "${prefix}_DATA_DIR=$scratch/data" bash scripts/build/forge.sh run --locked -p ws-desktop
