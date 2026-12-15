#!/bin/sh
# Local, non-debuggable APK. No publishing or device installation.
set -eu
umask 077
cd "$(dirname "$0")"
if [ -z "${JAVA_HOME:-}" ] && [ -d /opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home ]; then
    export JAVA_HOME=/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home
fi
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export PATH="${JAVA_HOME:-/usr}/bin:$HOME/.cargo/bin:$ANDROID_HOME/build-tools/36.0.0:$PATH"
if [ -z "${MYNESS_SIGNING_FILE:-}" ]; then
    private="${XDG_DATA_HOME:-$HOME/.local/share}/myness-android/signing"
    mkdir -p "$private"
    export MYNESS_SIGNING_FILE="$private/local.p12"
    if [ ! -e "$private/pass" ] && [ ! -e "$MYNESS_SIGNING_FILE" ]; then
        openssl rand -hex 32 > "$private/pass"
    fi
    MYNESS_SIGNING_PASSWORD=$(cat "$private/pass")
    export MYNESS_SIGNING_PASSWORD
    if [ ! -e "$MYNESS_SIGNING_FILE" ]; then
        keytool -genkeypair -alias myness -keystore "$MYNESS_SIGNING_FILE" -storetype PKCS12 \
          -keyalg RSA -keysize 3072 -validity 10000 -dname "CN=Myness Android Local" \
          -storepass:env MYNESS_SIGNING_PASSWORD -keypass:env MYNESS_SIGNING_PASSWORD
    fi
fi
./gradlew --no-daemon :app:testReleaseUnitTest :app:assembleRelease "$@"
out=build/Myness-Android-arm64.apk
mkdir -p build
cp app/build/outputs/apk/release/app-release.apk "$out"
apksigner verify --verbose "$out"
zipalign -c -P 16 4 "$out"
shasum -a 256 "$out"
