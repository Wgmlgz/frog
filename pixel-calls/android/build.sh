#!/bin/bash
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
sdk=${ANDROID_HOME:-"$HOME/Library/Android/sdk"}
jdk=${JAVA_HOME:-"/Applications/Android Studio.app/Contents/jbr/Contents/Home"}
platform=${ANDROID_PLATFORM:-android-36}
tools=${ANDROID_BUILD_TOOLS:-36.1.0}
android_jar="$sdk/platforms/$platform/android.jar"
d8="$sdk/build-tools/$tools/d8"
output=${1:-"$root/helper.jar"}
export JAVA_HOME="$jdk"

if [[ ! -x "$jdk/bin/javac" || ! -x "$d8" || ! -f "$android_jar" ]]; then
    printf 'Set JAVA_HOME, ANDROID_HOME, ANDROID_PLATFORM and ANDROID_BUILD_TOOLS to your installed toolchain.\n' >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
"$jdk/bin/javac" --release 11 -cp "$android_jar" -d "$work" "$root"/src/dev/abin/phonebridge/*.java
"$d8" --min-api 33 --lib "$android_jar" --output "$work/helper.jar" "$work"/dev/abin/phonebridge/*.class
mkdir -p "$(dirname "$output")"
mv "$work/helper.jar" "$output"
