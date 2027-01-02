# Partita
[简体中文](README.md) | English

A desktop organizer for Windows 11 (Windows 10 users can try it at their own risk), formerly called MyDesktop. Partita sorts your desktop icons into translucent zones to keep the desktop tidy. The icons are only shown in a different place: the files always stay on your desktop, and when you exit Partita the desktop goes back to how it was.

![Partita desktop overview: shortcuts, documents, archives and programs sorted into zones, documents, pictures and media merged into tabs, and the Downloads folder shown on the right](docs/images/en/overview.jpg)

*The images are made from the project's demo assets; file names and layouts are examples.*

## 1. Features

### 1.1 Highlights

**Tabs: several zones share one spot on the desktop**

Drag a zone onto another zone's title bar to merge them. Hover over or click a tab to switch between documents, pictures and media; hold Shift and drag a tab to reorder it or split it back into its own zone.

![Tabs: documents, pictures and media merged into one zone, switched to the Pictures tab by hovering over it](docs/images/en/tabs.jpg)

**Peek: see the desktop in one keystroke and find any icon by name**

Press Ctrl+Alt+Space and all zones and desktop icons float above the current window, together with a search box. Type a name to find icons on the desktop and in zones (Chinese names can also be found by pinyin or initials), and press Enter to open one. Search results also show which zone each icon is in. Press Esc or click an empty area to go back.

![Peek: zones float above a browser window, and typing note finds Notepad and Meeting Notes and shows which zone each one is in](docs/images/en/search.jpg)

**Folder zones: keep frequently used folders right on the desktop**

Turn a folder such as Downloads into a zone and see its files and pictures directly. Double-click a folder to go into it, click any part of the path in the title bar to go back, and click the magnifier in the title bar to filter by name.

![Folder zone: browsing the 2026 folder under Pictures in the Downloads zone, with a clickable path in the title bar](docs/images/en/folder.jpg)

**Tidy up: sort a cluttered desktop in one go**

Choose "Tidy up desktop…" from the desktop context menu. Partita first shows how many icons each zone will get, and after you confirm, the icons fly from where they were into their zones. The files are only shown in zones and stay on your desktop; turn on automatic tidying and new downloads are sorted as they arrive.

![Tidy up: a desktop full of icons, with a dialog saying 31 desktop icons will be sorted into 6 zones](docs/images/en/tidy.jpg)

**Your look: every zone can look different**

Each zone can have its own color, opacity and background effect (translucent, frosted glass or system acrylic), and you can add faint staff lines as decoration. Once one zone looks right, right-click it and choose "Apply appearance to all zones" to use the same look everywhere.

![Appearance: the Shortcuts, Documents, Archives, Programs and other zones each in their own color, with faint staff lines in the title bars and behind the icons](docs/images/en/appearance.jpg)

**Privacy mode: hide everything in one keystroke while sharing your screen**

Press Ctrl+Alt+P and icons turn into same-colored blobs while names and zone titles are blurred; pointing at an icon reveals it. Press it again to turn privacy mode off. Desktop icons, zones, folder zones and smart zones each have their own choice of what to obscure.

![Privacy mode: icons shown as blobs and names and zone titles blurred, with only Notepad under the pointer shown as it is](docs/images/en/privacy.jpg)

### 1.2 All features

- **Zones**: create translucent zones on the desktop and sort icons into them, including system icons such as This PC and Recycle Bin. Zones can be moved and resized freely and snap into place (while resizing you can see how many columns and rows fit), and they never overlap: drop one onto another and it moves to the nearest free spot. Draw a box around several zones on an empty part of the desktop to move them together. Zones can be locked in position and size to prevent accidental changes, and they stay visible when you press Win+D to show the desktop
- **Roll-up and title bar**: double-click the title bar to roll a zone up; it expands again when the mouse moves over it. Zones docked to the bottom, left or right edge of the screen keep their title bar on that side and roll up toward that edge. Rolled-up zones can hide their title bar too and expand when the mouse reaches their spot, optionally leaving a thin line to show where they are. You can also hide the title bar so the icons fill the whole zone, and hold Alt to drag the zone from anywhere inside it
- **Icon layout**: sort icons in a zone by name, type, size or date modified, drag them into your own order, or use "Free layout" to put them in any slot with gaps in between. Right-click an icon and choose "Pin to top of zone" to keep it first, or "Highlight" to give an important file a colored background (six presets or your own color)
- **Tabs**: drop a zone onto another zone's title bar to merge them into one zone with tabs and save desktop space; hover over a tab, click it or scroll over the tabs to switch. Hold Shift and drag a tab to reorder it, or drag it out of the title bar to split it off; the tab's context menu can also move it left or right or split it. Each tab keeps its own icons, appearance, sort order and rules
- **Tidy up**: sort desktop icons into zones by type (shortcuts, folders, documents, pictures, media, archives, programs and more) in one go; turn on automatic tidying to sort new downloads as they arrive. Besides extensions, rules can match names (with `*` and `?` wildcards) and the program a shortcut points to, and built-in app categories cover design, social, download, media, development, gaming and more. Right-click an icon in a zone and choose "Always put files like these here…" to create a rule on the spot
- **Folder zones**: a zone can show the contents of any folder, such as Downloads, without opening File Explorer. Double-click a folder to go into it and click any part of the path in the title bar to go back; click the magnifier in the title bar or press Ctrl+F to filter by name. Right-clicking an empty area gives the same menu as in File Explorer, with New, Paste, Undo and more. In File Explorer, right-click a folder and choose "Map to a desktop zone", or use "Send to" → "Partita - Folder zone", to create one directly
- **Smart zones**: show the files in a folder that match conditions, such as "Downloads from the last 7 days" or "Downloaded installers". New files show up automatically and nothing is moved. Create one from the tray, a zone's menu, the desktop context menu, a folder's context menu or "Send to"
- **Works like the Windows desktop**: double-click to open (single-click can be turned on separately for zones and the desktop), context menus, rename, delete, copy and paste, box selection, arrow keys and type-to-select all work as usual. Drag icons between zones, between a zone and the desktop, or between a zone and File Explorer; dropping onto a folder, a program or the Recycle Bin works just like in File Explorer. Icons that are not in a zone keep the Windows desktop arrangement and stay clear of the zones
- **Preview with Space**: select an icon in a zone or on the desktop and press Space to preview the file with QuickLook, PowerToys Peek, Seer or a program of your choice; Settings detects which one is installed
- **Peek and search**: press Ctrl+Alt+Space (changeable in Settings) and zones and desktop icons float above the current window, together with a search box that first lists frequently used items and all icons. Type a name (Chinese names also match pinyin or initials) to find icons in zones and on the desktop, and press Enter to open one; press Esc, click an empty area or open an icon to go back
- **Zone password lock**: right-click a zone and choose "Lock" → "Password lock" to show its contents only after you enter a password or verify with Windows Hello (PIN, fingerprint or face). The zone locks again as soon as it rolls up, or 3 seconds (adjustable) after the pointer leaves it, and Peek does not find the icons inside
- **Privacy mode**: when sharing your screen, recording, or with people around, press Ctrl+Alt+P (or use the tray menu or the desktop context menu) to replace icons with same-colored blobs and blur names and zone titles; desktop icons, zones, folder zones and smart zones each have their own choice of what to obscure. Pointing at an icon reveals it and pointing at a title bar reveals the zone title; you can also reveal them only while the desktop is in the foreground, or never
- **Double-click the desktop to hide**: double-click an empty spot on the desktop to hide or show icons and zones; choose whether to hide "Icons and zones", "Desktop icons only" or "Zones only". You can also choose whether they are shown or hidden at startup, or kept as they were when you last exited
- **Draw a zone**: drag with the left mouse button on an empty part of the desktop, then click "Create zone" or "Create folder zone…" next to the box to create a zone right there; dragging over icons only selects them, and holding Alt while dragging creates a zone and moves the enclosed icons into it
- **Your look**: zones use a frosted-glass effect that shows the wallpaper by default; each zone can have its own color, opacity, background effect (translucent, frosted glass or system acrylic), border, icon size, icon labels, view and sort order, and "Apply appearance to all zones" copies a look you like to every other zone. List view spreads into several columns to fit the zone width, and details view lists date modified, type and size like File Explorer (click a column header to sort, drag the dividers to resize columns)
- **Fine-tuning**: set the font and size separately for zones and desktop icons, with the size following the Windows text size by default; let icons and text fade together with the background opacity; choose which extensions show thumbnails (pictures and videos by default); on the Overlays page, pick and order overlays such as TortoiseGit or cloud sync status, including ones File Explorer has no room to show; add faint staff lines to zones as decoration; turn off shortcut arrows or the icon fly-in animation
- **Multiple monitors and scaling**: zone layouts are remembered separately for each monitor setup and scaling level; when you unplug an external monitor, zones move to where you can see them, and they go back when you plug it in again. If a zone ends up off screen, "Reset zone positions" in the tray menu brings it back
- **Backup and restore**: a backup is made automatically before tidying up or deleting a zone, and you can back up or export to a file at any time; undo mistakes with one click in Settings. "Reset all settings" restores the settings on every page and the rules to their defaults without touching your zones and icons
- **Desktop context menu**: the desktop's right-click menu has a Partita entry for creating zones, folder zones and smart zones, tidying up, toggling privacy mode, choosing what double-click hides, and opening Settings
- **English and Chinese**: the interface follows the Windows display language: Simplified Chinese on Chinese systems and English on all others. You can also switch it in Settings → General → Display language
- **Automatic updates**: new versions are announced in the notification area without interrupting you; after you confirm, the update is downloaded, its signature is checked, and it is installed and restarted automatically
- **Safe to use**: putting desktop icons in a zone only records which zone they belong to and doesn't move the files. Folder zones show real folders, so dragging files into one moves or copies them. After you exit Partita the desktop is exactly as before, and if the program closes unexpectedly the desktop icons come back automatically. For gaming or to save memory, turn off hardware acceleration in Settings. Not sure how to do something? See Settings → Help
## 2. Install and uninstall
### 2.1 Install
Supports Windows 11 (64-bit). Setup and everyday features have also been tested on Windows 10 22H2 (64-bit) in a virtual machine, but compatibility isn't guaranteed on every PC.

Partita comes in two versions. Both are free and keep the same features. They install to the same place, so only one is installed at a time, and they share the same zones and settings:

| | Classic | Rust version |
| --- | --- | --- |
| Version number | 1.x | 2.x, rewritten in Rust |
| .NET 10 Desktop Runtime | Needed. Setup installs it if it's missing | Not needed |
| Memory use | More than the Rust version | Less |
| Installer | `Partita-Setup-<version>.exe` (online, smaller)<br>`Partita-Offline-<version>.exe` (works without internet access) | `Partita-Rust-Setup-<version>.exe` (one installer with everything included, so it installs offline too) |
| GitHub | [Latest release](https://github.com/mizepeng/partita/releases/latest) | [Releases tagged rust-v](https://github.com/mizepeng/partita/releases?q=rust-v) |

If you already have Partita, you can switch to the other version under Settings → About (Classic needs to be 1.28.0 or later). A backup is made first. See the [FAQ](https://mizepeng.github.io/partita/en/faq/#editions) for help choosing and switching.

1. Download an installer from the [website](https://mizepeng.github.io/partita/en/#download) or GitHub
2. Run the installer and follow the steps. If you see "Windows protected your PC", click "More info" → "Run anyway". If it says "Setup was unable to create the directory", right-click the installer and choose "Run as administrator"; if that still fails, temporarily allow the installer in your security software and try again
3. After you click "Finish", Partita starts automatically and asks on first launch whether to tidy up the desktop. From then on its icon is in the notification area at the bottom right of the taskbar (it may be hidden under "^"); right-click the icon to create zones, open Settings or exit

The installer also takes care of the following, with nothing else to do:
- For Classic, if the .NET 10 Desktop Runtime is missing, the online installer downloads it from Microsoft (about 60 MB). The offline installer includes it.
- Partita is added to the desktop context menu
- Start with Windows (you can untick this during setup, and turn it on or off later from the tray menu)
### 2.2 Uninstall
In "Settings → Apps → Installed apps", find "Partita Classic" (called 「格律 经典版」 on Chinese Windows; older versions are listed as "Partita" or 「格律」), or "Partita Rust" (「格律 Rust 版」) for the Rust version, and click "Uninstall". The desktop goes back to how it was. You will be asked whether to also delete your zone settings and backups; they are kept by default, so you can pick up where you left off after reinstalling.
## 3. Feedback and suggestions
Problems and ideas are welcome in [Issues](https://github.com/mizepeng/partita/issues/new/choose) (writing in English is fine). When reporting a problem, attach `app.log` from the data folder (Settings → About → Settings and log folder); it makes the cause much easier to find.

The source code is public only so that it can be read. **This is not an open-source project and code contributions (pull requests) are not accepted**: pull requests will be closed without being merged. Please share good ideas through an issue; if adopted, the author implements them. The code is copyrighted by the author and may not be copied, modified or redistributed without permission.
## 4. Credits
Thanks to everyone who reported problems, patiently helped track them down, or suggested good ideas. The list is in [THANKS.md](docs/THANKS.md) (in Chinese), and in the app under Settings → Credits.
