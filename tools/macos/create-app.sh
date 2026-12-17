#!/bin/zsh
set -euo pipefail

# Optional interactive builder for a macOS Desktop .app launcher.
# Terminal launching (`./start-macos.sh`) remains the default for debugging.

ROOT="$(cd "$(dirname "$0")/../.." && pwd -P)"

echo "=== Optional macOS Desktop .app Launcher Creator ==="
echo "Repo: $ROOT"
echo ""

printf "App name [VODKA macOS]: "
read -r APP_NAME
APP_NAME="${APP_NAME:-VODKA macOS}"

printf "Path to icon PNG/JPG (drag & drop from Finder, or press Return to skip): "
read -r ICON_PATH
# Strip surrounding quotes and trailing spaces from Finder drag-and-drop.
ICON_PATH="${ICON_PATH#"${ICON_PATH%%[![:space:]]*}"}"
ICON_PATH="${ICON_PATH%"${ICON_PATH##*[![:space:]]}"}"
ICON_PATH="${ICON_PATH#\'}"
ICON_PATH="${ICON_PATH%\'}"
ICON_PATH="${ICON_PATH#\"}"
ICON_PATH="${ICON_PATH%\"}"
ICON_PATH="${ICON_PATH//\\ / }"

printf "CrossOver Preview path [/Applications/CrossOver Preview.app]: "
read -r WINE_APP
WINE_APP="${WINE_APP:-/Applications/CrossOver Preview.app}"

printf "Enable HDR10 (D3DM_ENABLE_HDR=1 LARP_HDR=1)? [Y/n]: "
read -r USE_HDR
USE_HDR="${USE_HDR:-Y}"

printf "Auto-fullscreen game window on launch? [Y/n]: "
read -r AUTO_FS
AUTO_FS="${AUTO_FS:-Y}"

APP_DIR="$HOME/Desktop/${APP_NAME}.app"
CONTENTS="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RES_DIR="$CONTENTS/Resources"

if [ -d "$APP_DIR" ]; then
  printf "\n'%s' already exists. Overwrite it? [y/N]: " "$APP_DIR"
  read -r OVERWRITE
  case "$OVERWRITE" in
    y|Y|yes|YES) rm -rf "$APP_DIR" ;;
    *) echo "Cancelled."; exit 0 ;;
  esac
fi

mkdir -p "$MACOS_DIR" "$RES_DIR"

# Optional Retina .icns generation from user-supplied PNG/JPG.
ICON_PLIST_ENTRY=""
if [ -n "$ICON_PATH" ]; then
  if [ ! -f "$ICON_PATH" ]; then
    echo "Warning: icon file not found at '$ICON_PATH' — continuing without custom icon."
  else
    TMP_ICON_DIR="$(mktemp -d)"
    ICONSET="$TMP_ICON_DIR/AppIcon.iconset"
    mkdir -p "$ICONSET"
    MASTER_PNG="$TMP_ICON_DIR/master_1024.png"

    # Pad onto a centered 1024x1024 transparent RGBA square using AppKit.
    swift - "$ICON_PATH" "$MASTER_PNG" <<'SWIFT'
import AppKit
import Foundation

let args = CommandLine.arguments
guard args.count == 3, let src = NSImage(contentsOfFile: args[1]) else {
    fputs("Failed to load icon image\n", stderr)
    exit(1)
}
let canvas: CGFloat = 1024
let pad: CGFloat = 64
let maxDim = canvas - pad * 2
let srcSize = src.size
let scale = min(maxDim / max(srcSize.width, 1), maxDim / max(srcSize.height, 1))
let dstW = srcSize.width * scale
let dstH = srcSize.height * scale
let dstRect = NSRect(x: (canvas - dstW) / 2, y: (canvas - dstH) / 2, width: dstW, height: dstH)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: Int(canvas),
    pixelsHigh: Int(canvas),
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
NSColor.clear.set()
NSRect(x: 0, y: 0, width: canvas, height: canvas).fill()
src.draw(in: dstRect, from: .zero, operation: .sourceOver, fraction: 1.0)
NSGraphicsContext.restoreGraphicsState()

guard let png = rep.representation(using: .png, properties: [:]) else { exit(1) }
try png.write(to: URL(fileURLWithPath: args[2]))
SWIFT

    for sz in 16 32 128 256 512; do
      sips -z "$sz" "$sz" "$MASTER_PNG" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
      sz2=$((sz * 2))
      sips -z "$sz2" "$sz2" "$MASTER_PNG" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
    done
    iconutil -c icns "$ICONSET" -o "$RES_DIR/AppIcon.icns"
    rm -rf "$TMP_ICON_DIR"
    ICON_PLIST_ENTRY="  <key>CFBundleIconFile</key>
  <string>AppIcon</string>"
  fi
fi

# Build Info.plist (NSAppSleepDisabled=true prevents macOS App Nap throttling).
cat > "$CONTENTS/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>launch</string>
  <key>CFBundleIdentifier</key>
  <string>local.vodka.macos.launcher</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key>
  <string>${APP_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSAppSleepDisabled</key>
  <true/>
${ICON_PLIST_ENTRY}
</dict>
</plist>
PLIST

HDR_LINES=""
case "$USE_HDR" in
  n|N|no|NO) ;;
  *) HDR_LINES='  D3DM_ENABLE_HDR=1 \
  LARP_HDR=1 \' ;;
esac

FS_BLOCK=""
case "$AUTO_FS" in
  n|N|no|NO) ;;
  *) FS_BLOCK='# Gently wait for the game window and enter native macOS fullscreen once.
(
  for _ in {1..45}; do
    sleep 1
    if osascript -e '\''
      tell application "System Events"
        repeat with p in (every application process whose visible is true)
          try
            repeat with w in (every window of p)
              if (name of w) contains "Americas" then
                set frontmost of p to true
                if (value of attribute "AXFullScreen" of w) is false then
                  set value of attribute "AXFullScreen" of w to true
                end if
                return "ok"
              end if
            end repeat
          end try
        end repeat
      end tell
      return "wait"
    '\'' 2>/dev/null | grep -q "ok"; then
      exit 0
    fi
  done
) &' ;;
esac

cat > "$MACOS_DIR/launch" <<LAUNCHER
#!/bin/zsh
export PATH="/opt/homebrew/opt/rustup/bin:/opt/homebrew/opt/llvm/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
cd "${ROOT}" || exit 1

mkdir -p "${ROOT}/logs"
LOG_FILE="${ROOT}/logs/run-\$(date +%Y%m%d-%H%M%S).txt"
ln -sfn "\$LOG_FILE" "${ROOT}/logs/latest.txt"

SKIP_BUILD_FLAG=""
if [ -f "${ROOT}/target/x86_64-pc-windows-gnullvm/release/vodka.exe" ]; then
  SKIP_BUILD_FLAG="1"
fi

${FS_BLOCK}

exec env \\
  VODKA_SKIP_BUILD="\$SKIP_BUILD_FLAG" \\
  D3DM_MTL4=1 \\
${HDR_LINES}
  LARP_SUBRENDER_WORKERS=5 \\
  LARP_DSTORAGE_WORKERS=8 \\
  LARP_THIN_EARLY_PRIORITY=1 \\
  LARP_THIN_LARGEST_FIRST=1 \\
  LARP_MACOS_FRAME_PRIORITY=1 \\
  ./start-macos.sh --wine "${WINE_APP}" --console series-x --output 1080p --render-mode quality --fsr4 full-rg \\
  > "\$LOG_FILE" 2>&1
LAUNCHER

chmod +x "$MACOS_DIR/launch"
touch "$APP_DIR"

echo ""
echo "Created: $APP_DIR"
echo "Logs will be saved to: $ROOT/logs/latest.txt"
echo "(First launch via Terminal './start-macos.sh' is still recommended so you can select your game folder and see build progress.)"
