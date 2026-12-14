#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

HAS_SPIRV_VAL=0
if command -v spirv-val >/dev/null 2>&1; then
	HAS_SPIRV_VAL=1
fi

HAS_DXC=0
if command -v dxc >/dev/null 2>&1; then
	HAS_DXC=1
fi

if [ "$#" -gt 0 ]; then
	FILES=()
	for arg in "$@"; do
		if [ -f "$arg" ]; then
			FILES+=("$arg")
		elif [ -f "$DIR/$arg" ]; then
			FILES+=("$DIR/$arg")
		elif [ -f "$DIR/$arg.qw" ]; then
			FILES+=("$DIR/$arg.qw")
		else
			echo "error: shader not found: $arg" >&2
			exit 1
		fi
	done
else
	mapfile -t FILES < <(find "$DIR" -maxdepth 1 -name '*.qw' | sort)
fi

if [ "${#FILES[@]}" -eq 0 ]; then
	echo "No .qw shader files found in $DIR"
	exit 0
fi

for src in "${FILES[@]}"; do
	base="$(basename "$src" .qw)"
	spv_out="$DIR/${base}.spv"
	dxil_out="$DIR/${base}.dxil"

	echo "Compiling $base -> .spv + .dxil"
	qw compile --target spirv-unknown-vulkan --outdir "$TMP/spv_$base" -o "$spv_out" --path "$src"
	if [ "$HAS_SPIRV_VAL" -eq 1 ]; then
		spirv-val "$spv_out"
	fi

	qw compile --target dxil-unknown-directx --outdir "$TMP/dxil_$base" -o "$dxil_out" --path "$src"
	if [ "$HAS_DXC" -eq 1 ]; then
		magic="$(head -c 4 "$dxil_out" || true)"
		if [ "$magic" != "DXBC" ]; then
			echo "error: $dxil_out does not start with DXBC magic" >&2
			exit 1
		fi
	fi
done

echo "Compiled ${#FILES[@]} shader(s) successfully."
