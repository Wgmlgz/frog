#!/bin/bash
set -euo pipefail
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export JAVA_HOME="${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"
sdk="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
build_tools="$sdk/build-tools/${ANDROID_BUILD_TOOLS:-36.1.0}"
sdk_jar="$sdk/platforms/${ANDROID_PLATFORM:-android-36}/android.jar"
debug_keystore="${ANDROID_DEBUG_KEYSTORE:-$HOME/.android/debug.keystore}"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

mkdir "$work/classes" "$work/dex"
"$JAVA_HOME/bin/javac" --release 11 -cp "$sdk_jar" -d "$work/classes" "$root/src/dev/pixelcall/screening/"*.java
"$build_tools/d8" --min-api 35 --lib "$sdk_jar" --output "$work/dex" "$work/classes/dev/pixelcall/screening/"*.class
"$build_tools/aapt2" link -I "$sdk_jar" --manifest "$root/AndroidManifest.xml" -o "$work/unsigned.apk"
(cd "$work/dex" && zip -q "../unsigned.apk" classes.dex)
"$build_tools/zipalign" -p 4 "$work/unsigned.apk" "$work/aligned.apk"
"$build_tools/apksigner" sign --ks "$debug_keystore" --ks-pass pass:android --out "$work/screening.apk" "$work/aligned.apk"
mv "$work/screening.apk" "$root/../screening.apk"
