#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ANDROID_DIR="$ROOT_DIR/packaging/android"
OUT_DIR="$ROOT_DIR/target/android-apk"
JNI_DIR="$OUT_DIR/jniLibs"
ABI="${1:-arm64-v8a}"
API_LEVEL=29

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/28.2.13676358}"
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
export MOCHI_ANDROID_RES_OUT="$OUT_DIR/res"

BUILD_TOOLS="$ANDROID_HOME/build-tools/36.0.0"
PLATFORM_JAR="$ANDROID_HOME/platforms/android-36/android.jar"
export ANDROID_JAR="$PLATFORM_JAR"

AAPT2="$BUILD_TOOLS/aapt2"
ZIPALIGN="$BUILD_TOOLS/zipalign"
APKSIGNER="$BUILD_TOOLS/apksigner"

mkdir -p "$OUT_DIR" "$JNI_DIR"

echo "==> [1/6] Building libmochi_hub.so and libmochi_studio.so via cargo-ndk..."
cd "$ROOT_DIR"
cargo ndk -t "$ABI" -P "$API_LEVEL" -o "$JNI_DIR" build -p mochi_hub --lib --release
cargo ndk -t "$ABI" -P "$API_LEVEL" -o "$JNI_DIR" build -p mochi_studio --lib --release --features embed_shaders

for SO_PATH in "$JNI_DIR/$ABI/libmochi_hub.so" "$JNI_DIR/$ABI/libmochi_studio.so"; do
    if [[ ! -f "$SO_PATH" ]]; then
        echo "ERROR: Expected $SO_PATH not found" >&2
        exit 1
    fi
done

# The driver exists for this ABI only. libadrenotools opens it as a file, so the manifest asks for extracted libraries.
ADRENO_DIR=""
if [[ "$ABI" == "arm64-v8a" ]]; then
    ADRENO_DIR="$ROOT_DIR/target/export-templates/android/adreno-driver"
    [[ -f "$ADRENO_DIR/libmochi_vulkan.so" ]] || "$ANDROID_DIR/adreno-driver/build.sh"
fi

READELF="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"
if "$READELF" -d "$JNI_DIR/$ABI/"libmochi_*.so | grep -q "libc++_shared.so"; then
    case "$ABI" in
        arm64-v8a) NDK_TRIPLE="aarch64-linux-android" ;;
        armeabi-v7a) NDK_TRIPLE="arm-linux-androideabi" ;;
        *) NDK_TRIPLE="" ;;
    esac
    LIBCXX="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/$NDK_TRIPLE/libc++_shared.so"
    if [[ -n "$NDK_TRIPLE" && -f "$LIBCXX" ]]; then
        echo "==> Copying libc++_shared.so into $JNI_DIR/$ABI/"
        cp -f "$LIBCXX" "$JNI_DIR/$ABI/libc++_shared.so"
    fi
fi

echo "==> [2/6] Compiling NimbusActivity.kt (Hub) and NimbusEditorActivity (its copy, for the editor) -> classes.dex..."
NIMBUS_KT="$(cargo metadata --format-version 1 | python3 -c '
import json, os, sys
meta = json.load(sys.stdin)
for pkg in meta.get("packages", []):
    if pkg.get("name") == "nimbus_platform":
        p = os.path.join(os.path.dirname(pkg["manifest_path"]), "android", "org", "qaos", "nimbus", "NimbusActivity.kt")
        if os.path.isfile(p):
            print(p)
            sys.exit(0)
sys.exit(1)
')"
if [[ -z "$NIMBUS_KT" || ! -f "$NIMBUS_KT" ]]; then
    echo "ERROR: Could not locate NimbusActivity.kt via cargo metadata" >&2
    exit 1
fi

CLASSES_DIR="$OUT_DIR/classes"
DEX_DIR="$OUT_DIR/dex"
rm -rf "$CLASSES_DIR" "$DEX_DIR"
mkdir -p "$CLASSES_DIR" "$DEX_DIR"
# Two activity classes, so the editor can have its own process and library (see AndroidManifest.xml).
EDITOR_KT="$OUT_DIR/NimbusEditorActivity.kt"
sed 's/\bNimbusActivity\b/NimbusEditorActivity/g' "$NIMBUS_KT" > "$EDITOR_KT"
if ! grep -q "^class NimbusEditorActivity:" "$EDITOR_KT"; then
    echo "ERROR: Could not derive NimbusEditorActivity from $NIMBUS_KT" >&2
    exit 1
fi
kotlinc -jvm-target 1.8 \
    -Xmetadata-version=2.0.0 \
    -Xno-param-assertions \
    -Xno-call-assertions \
    -Xno-receiver-assertions \
    -classpath "$PLATFORM_JAR" \
    -d "$CLASSES_DIR" \
    "$NIMBUS_KT" "$EDITOR_KT"
if javap -p -c "$CLASSES_DIR/org/qaos/nimbus/"*.class | grep -i "kotlin/"; then
    echo "ERROR: Unexpected kotlin-stdlib bytecode reference in NimbusActivity!" >&2
    exit 1
fi
"$BUILD_TOOLS/d8" --min-api "$API_LEVEL" --lib "$PLATFORM_JAR" --output "$DEX_DIR" \
    "$CLASSES_DIR/org/qaos/nimbus/"*.class

echo "==> [3/6] Compiling resources & linking AndroidManifest.xml with aapt2..."
UNALIGNED_APK="$OUT_DIR/mochi_studio.unaligned.apk"
ALIGNED_APK="$OUT_DIR/mochi_studio.aligned.apk"
FINAL_APK="$OUT_DIR/mochi_studio.apk"
RES_ZIP="$OUT_DIR/res.zip"
rm -f "$UNALIGNED_APK" "$ALIGNED_APK" "$FINAL_APK" "$FINAL_APK.idsig" "$RES_ZIP"

AAPT2_RES_ARGS=()
if [[ -d "$ANDROID_DIR/res" ]]; then
    mkdir -p "$MOCHI_ANDROID_RES_OUT"
    cp -rf "$ANDROID_DIR/res/"* "$MOCHI_ANDROID_RES_OUT/"
fi
if [[ -d "$MOCHI_ANDROID_RES_OUT" ]]; then
    "$AAPT2" compile --dir "$MOCHI_ANDROID_RES_OUT" -o "$RES_ZIP"
    AAPT2_RES_ARGS+=("$RES_ZIP")
fi

"$AAPT2" link \
    -I "$PLATFORM_JAR" \
    --manifest "$ANDROID_DIR/AndroidManifest.xml" \
    "${AAPT2_RES_ARGS[@]}" \
    -o "$UNALIGNED_APK"

echo "==> [4/6] Packaging classes.dex, lib/$ABI/*.so and the Adreno driver into APK..."
python3 - "$UNALIGNED_APK" "$JNI_DIR/$ABI" "$ABI" "$DEX_DIR/classes.dex" "$ADRENO_DIR" <<'PY'
import os
import sys
import zipfile

apk_path, so_dir, abi, dex_path, adreno_dir = sys.argv[1:]
with zipfile.ZipFile(apk_path, "a") as zf:
    zf.write(dex_path, "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
    print("    added classes.dex (deflated)")
    for folder in filter(None, [so_dir, adreno_dir]):
        for fname in sorted(os.listdir(folder)):
            arc = f"lib/{abi}/{fname}" if fname.endswith(".so") else f"assets/licenses/{fname}"
            zf.write(os.path.join(folder, fname), arc, compress_type=zipfile.ZIP_DEFLATED)
            print(f"    added {arc} (deflated)")
PY

echo "==> [5/6] Aligning APK..."
"$ZIPALIGN" -f 4 "$UNALIGNED_APK" "$ALIGNED_APK"

KEYSTORE="$OUT_DIR/debug.keystore"
if [[ ! -f "$KEYSTORE" ]]; then
    echo "==> Generating debug keystore..."
    keytool -genkeypair -v \
        -keystore "$KEYSTORE" \
        -storepass android \
        -alias androiddebugkey \
        -keypass android \
        -keyalg RSA \
        -keysize 2048 \
        -validity 10000 \
        -dname "CN=Android Debug,O=Android,C=US"
fi

echo "==> [6/6] Signing APK..."
"$APKSIGNER" sign \
    --v4-signing-enabled false \
    --ks "$KEYSTORE" \
    --ks-pass pass:android \
    --ks-key-alias androiddebugkey \
    --key-pass pass:android \
    --out "$FINAL_APK" \
    "$ALIGNED_APK"

rm -f "$UNALIGNED_APK" "$ALIGNED_APK"
echo "==> Done: $FINAL_APK"
