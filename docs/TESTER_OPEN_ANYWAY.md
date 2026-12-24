Open Orbitty (read this first)

This Alpha is signed with an Apple Developer ID certificate and notarized by Apple. Drag Orbitty into Applications, eject the disk image, and double-click Orbitty to open normally. Tested on macOS 26.

1. You need an Apple silicon Mac running macOS 15 or later. Apple silicon Macs (M1 or newer) only. If BUILD_INFO.txt says architectures: x86_64 arm64, the disk image is universal and also runs on Intel Macs.

2. Open the disk image. Drag Orbitty onto Applications. If /Applications asks for an admin password, drag it into your home ~/Applications folder instead (create that folder if needed). Before ejecting, open or copy BUILD_INFO.txt (you will need it if something goes wrong). Eject the disk image. Do not run Orbitty from the disk image. macOS would start a temporary copy, and the Accessibility permission would not stick.

3. In Applications, double-click Orbitty. A notarized Developer ID build should open normally.

4. Orbitty then asks for Accessibility. It uses that to list windows and see which one is focused (titles and metadata only). On macOS 15–16 open System Settings → Privacy & Security → Accessibility; on macOS 26/27+ use Privacy & Security → Device Control and Data Access (not the top-level Vision/Hearing Accessibility sidebar item). Turn Orbitty on, go back to Orbitty, and click Retry. macOS shows a single scary warning mentioning email, keyboard, or screen recording for any app that uses window-focus permissions; Orbitty only reads local window titles/focus and never reads email, monitors keystrokes, or sends screen data off your Mac. If an older Orbitty switch is already on after upgrading or switching builds, remove or re-add this exact app path, then Retry.

5. Updates: quit Orbitty first, then replace it in Applications with the new copy. Accessibility should carry over, because the signing identity stays the same. That is not verified on every Mac. If it does not carry over, tell the person who sent you the build.

6. This alpha includes the companion in spirit form only (no faces). The companion stays hidden until you build the Comms outpost. The wheel lives on the screen edge (hover the edge, or press ⌘⇧O). Your copy is space.orbitty.alpha. Its files live in ~/Library/Application Support/space.orbitty.alpha. To uninstall: quit, drag Orbitty to the Trash, remove that folder, remove ~/.config/orbitty if present, remove any Orbitty entry added to MCP client configs (Claude Desktop, Cursor, Goose), and in Keychain Access delete items whose name starts with space.orbitty.alpha. or space.orbitty.seat.

7. If something goes wrong, send the macOS version, a screenshot, and the BUILD_INFO.txt you saved in step 2.

If macOS ever prompts on an unnotarized test build

On an unnotarized local test copy, macOS 15 or later may block the first open. Right-click then Open no longer gets past that block.

Open System Settings → Privacy & Security and scroll to Security. Next to the note that Orbitty was blocked, click Open Anyway. Enter an admin password, then click Open. Once per download.

Only if Open Anyway does not appear, paste this in Terminal, then open Orbitty from Applications:

xattr -dr com.apple.quarantine /Applications/Orbitty.app
