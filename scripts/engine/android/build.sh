#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
cpu=${1:-x64}
case "$cpu" in
  x64) abi=x86_64 ;;
  arm64) abi=arm64-v8a ;;
  *) echo "Expected x64 or arm64" >&2; exit 64 ;;
esac
pin=$(python3 "$repo/engine/patches/build/chromium-pin.py" commit)
version=$(sed -n 's/^version = //p' "$repo/engine/patches/build/helium-pins.ini")
work=$(mktemp -d "${RUNNER_TEMP:?}/ardia-android.XXXXXXXX")
tree="${ARDIA_ANDROID_TREE:-$work}"
mkdir -p "$tree" "$tree/gradle-home" "$tree/cargo-target"
results="$RUNNER_TEMP/ardia-comparison"
mkdir -p "$results"
export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:?}}"
export GRADLE_USER_HOME="$tree/gradle-home"
export CARGO_TARGET_DIR="$tree/cargo-target" CARGO_BUILD_JOBS=8
sdk="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
ndk=$(sed -n 's/^ndkVersion=//p' "$repo/packages/mobile-core/android/core.properties")
"$sdk" "platforms;android-36" "platforms;android-37.0" "build-tools;37.0.0" "ndk;$ndk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$ndk"

assemble() (
  variant=$1
  shift
  cd "$repo/apps/android"
  ./gradlew --no-daemon --max-workers=8 "-Pardia.core.abis=$abi" -PardiaEngineComparison=true \
    "-PardiaBuildRoot=$work/$variant" "$@" :app:assembleDebug :app:assembleDebugAndroidTest
  output="$work/$variant/app/outputs/apk"
  cp "$output/debug/app-debug.apk" "$results/$variant.apk"
  cp "$output/androidTest/debug/app-debug-androidTest.apk" "$results/$variant-test.apk"
)

assemble webview :stageChromiumAsm
python3 "$repo/scripts/engine/android/verify_remapper.py" "$work/webview/root/chromium-asm"
cd "$tree"
(
  if [[ ! -d "$tree/depot_tools/.git" ]]; then
    git clone -q --depth=1 https://chromium.googlesource.com/chromium/tools/depot_tools.git "$tree/depot_tools"
  fi
  export PATH="$tree/depot_tools:$tree/depot_tools/.cipd_bin:$PATH" DEPOT_TOOLS_UPDATE=0
  "$tree/depot_tools/ensure_bootstrap" </dev/null
  "$tree/depot_tools/python-bin/python3" --version
  mkdir -p "$tree/chromium"
  cd "$tree/chromium"
  cat > .gclient <<GCLIENT
solutions = [{'managed': False, 'name': 'src',
  'url': 'https://chromium.googlesource.com/chromium/src.git@refs/tags/$version',
  'custom_vars': {'checkout_pgo_profiles': False, 'source_tarball': False, 'siso_version': 'latest'},
  'custom_deps': {}, 'deps_file': 'DEPS', 'safesync_url': ''}]
target_os = ['android']
target_cpu = ['$cpu']
GCLIENT
  if [[ -d src/.git && "$(git -C src rev-parse HEAD 2>/dev/null || true)" == "$pin" ]]; then
    git -C src reset --hard -q "$pin"
    git -C src clean -fdq -e out -e .gclient
  else
    gclient sync --no-history --nohooks -j 16
  fi
  cd src
  [[ "$(git rev-parse HEAD)" == "$pin" ]] || { echo "Expected Chromium $pin" >&2; exit 1; }
  if [[ ! -f "$tree/.deps-$pin" ]]; then
    build/install-build-deps.py --android --no-prompt
    gclient runhooks
    touch "$tree/.deps-$pin"
  fi
  python3 "$repo/scripts/engine/android/prepare.py" "$PWD"
  gn_flags=$(python3 "$repo/scripts/engine/android/prepare.py" --gn-args "$cpu")
  PYTHONPATH="$repo/scripts/agent/python-worker-cap${PYTHONPATH:+:$PYTHONPATH}" \
    gn gen out/Ardia --root-target="//ardia/android:all" --args="$gn_flags"
  gn check out/Ardia --root-target="//ardia/android:all" "//ardia/android:*"
  autoninja -j "$(nproc)" -C out/Ardia ardia/android:ardia_chromium_apk ardia/android:ardia_chromium_aar
)
cd "$tree/chromium/src"
if ! python3 "$repo/scripts/engine/android/bundle.py" "$PWD/out/Ardia" "$abi" "$results/engine" "$work/webview/root/chromium-asm"; then
  tar -cf "$results/packaging-inputs.tar" chrome/VERSION out/Ardia/apks/ArdiaChromium.apk \
    out/Ardia/ArdiaChromiumJava.aar out/Ardia/obj/ardia/android/*.javac.jar \
    out/Ardia/gen/ardia/android/ardia_chromium_manifest/AndroidManifest.xml
  exit 1
fi
assemble chromium "-PardiaChromium=$results/engine"
python3 "$repo/scripts/engine/android/check_apk.py" "$results/webview.apk" "$results/chromium.apk" "$abi"
if [[ "$cpu" == x64 ]]; then
  PATH="$tree/depot_tools:$PATH" tools/android/avd/avd.py start --avd-config tools/android/avd/proto/android_34_google_apis_x64.textpb
  adb="$ANDROID_HOME/platform-tools/adb"
  "$adb" install "$results/chromium.apk"
  "$adb" install "$results/chromium-test.apk"
  "$adb" shell am instrument -w com.ardia.browser.chromium.preview.test/com.ardia.android.ChromiumSmoke | tee "$results/smoke.log"
  "$adb" exec-out screencap -p > "$results/chromium-smoke.png" || true
  grep -q 'ARDIA_CHROMIUM_TAB_PASS' "$results/smoke.log"
fi
