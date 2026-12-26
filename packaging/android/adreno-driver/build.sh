#!/usr/bin/env bash
# Builds what `adreno_driver: true` in the Android export settings puts into a game: Mesa's Turnip driver, and
# libadrenotools with a small library around it (loader.cpp) that opens it. Needs git, meson, ninja, cmake, python3 with
# mako, glslangValidator and the Android NDK.
set -euo pipefail

MESA=31ffcd5c6056fe6c07d7fca86ecef1ba7fc49183
ADRENOTOOLS=8fae8ce254dfc1344527e05301e43f37dea2df80
API_LEVEL=30

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$HERE/../../.." && pwd)"
WORK="$ROOT_DIR/target/adreno-driver"
OUT="$ROOT_DIR/target/export-templates/android/adreno-driver"
ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
NDK="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
BIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"

# fetch FOLDER URL COMMIT
fetch() {
    [[ -d "$1/.git" ]] || git init -q "$1"
    git -C "$1" rev-parse -q --verify "$3^{commit}" >/dev/null || git -C "$1" fetch -q --depth 1 "$2" "$3"
    git -C "$1" checkout -q "$3"
}

mkdir -p "$WORK"
echo "==> [1/4] Sources"
fetch "$WORK/mesa" https://gitlab.freedesktop.org/mesa/mesa.git "$MESA"
fetch "$WORK/adrenotools" https://github.com/bylaws/libadrenotools "$ADRENOTOOLS"
git -C "$WORK/adrenotools" submodule update -q --init --depth 1

echo "==> [2/4] Turnip"
cat > "$WORK/cross.ini" <<INI
[binaries]
ar = '$BIN/llvm-ar'
c = ['$BIN/aarch64-linux-android$API_LEVEL-clang']
cpp = ['$BIN/aarch64-linux-android$API_LEVEL-clang++', '-fno-exceptions', '-fno-unwind-tables', '-fno-asynchronous-unwind-tables', '--start-no-unused-arguments', '-static-libstdc++', '--end-no-unused-arguments']
c_ld = 'lld'
cpp_ld = 'lld'
strip = '$BIN/llvm-strip'
pkg-config = '/usr/bin/false'
[host_machine]
system = 'android'
cpu_family = 'aarch64'
cpu = 'armv8'
endian = 'little'
INI
[[ -f "$WORK/turnip/build.ninja" ]] || meson setup "$WORK/turnip" "$WORK/mesa" --cross-file "$WORK/cross.ini" \
    -Dbuildtype=release -Dstrip=true -Dplatforms=android -Dplatform-sdk-version=$API_LEVEL -Dandroid-stub=true \
    -Dandroid-libbacktrace=disabled -Degl=disabled -Dgallium-drivers= -Dvulkan-drivers=freedreno -Dfreedreno-kmds=kgsl
ninja -C "$WORK/turnip" src/freedreno/vulkan/libvulkan_freedreno.so

echo "==> [3/4] Loader"
cmake -S "$HERE" -B "$WORK/loader" -G Ninja -DCMAKE_BUILD_TYPE=Release -DADRENOTOOLS="$WORK/adrenotools" \
    -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" -DANDROID_ABI=arm64-v8a \
    -DANDROID_PLATFORM=android-28 -DANDROID_STL=c++_static
cmake --build "$WORK/loader"

echo "==> [4/4] $OUT"
rm -rf "$OUT"
mkdir -p "$OUT"
cp "$WORK/turnip/src/freedreno/vulkan/libvulkan_freedreno.so" "$OUT/"
find "$WORK/loader" -name '*.so' -exec cp {} "$OUT/" \;
"$BIN/llvm-strip" "$OUT"/*.so
{
    echo "Turnip, the Vulkan driver of Mesa (https://mesa3d.org), commit $MESA"
    echo
    (cd "$WORK/mesa/src" && grep -rIhoiE 'copyright (©|\(c\)|[0-9]{4}).*' freedreno vulkan util compiler | sed 's/[ */]*$//' | sort -u)
    echo
    sed '1,/^License-Text:/d' "$WORK/mesa/licenses/MIT" | sed '/^Copyright (c) <year>/d'
} > "$OUT/mesa.txt"
cp "$WORK/adrenotools/LICENSE" "$OUT/libadrenotools.txt"
cp "$WORK/adrenotools/lib/linkernsbypass/LICENSE" "$OUT/linkernsbypass.txt"
ls -l "$OUT"
