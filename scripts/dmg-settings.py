# dmgbuild settings for the Kite dmg; scripts/package-macos.sh passes -D app=<Kite.app> -D root=<repository>.
# dmgbuild writes the window layout into .DS_Store itself, without Finder or AppleScript, so it works on CI too.
# The background is brand/dmg-background.svg rendered to dmg-background.png (660x400) and @2x (1320x800);
# dmgbuild joins the two into one HiDPI TIFF. Kite.app sits at the start of the arrow, Applications at its end.
import os.path

app = defines["app"]  # noqa: F821 (dmgbuild provides `defines`)
root = defines["root"]  # noqa: F821

# Compressed and read-only, HFS+: opens on every macOS Kite runs on (11+).
format = "UDZO"
filesystem = "HFS+"

files = [app]
symlinks = {"Applications": "/Applications"}
# No hide_extensions: it sets FinderInfo on Kite.app, and a signed bundle must carry no such attributes.

# The volume icon in Finder and on the desktop while the dmg is mounted.
icon = os.path.join(root, "src-tauri/icons/icon.icns")
background = os.path.join(root, "brand/dmg-background.png")

# A plain window the size of the background: no toolbar, sidebar, path or status bar.
window_rect = ((200, 120), (660, 400))
default_view = "icon-view"
show_toolbar = False
show_sidebar = False
show_pathbar = False
show_status_bar = False
show_tab_view = False
show_icon_preview = False

icon_size = 128
text_size = 13
arrange_by = None
icon_locations = {
    os.path.basename(app): (170, 190),
    "Applications": (490, 190),
}
