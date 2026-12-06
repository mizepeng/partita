# Partita
[简体中文](README.md) | English

A desktop organizer for Windows 11 (Windows 10 users can try it at their own risk), formerly called MyDesktop. Partita sorts your desktop icons into translucent zones to keep the desktop tidy. The icons are only shown in a different place: the files always stay on your desktop, and when you exit Partita the desktop goes back to how it was.

![Partita desktop overview: shortcuts, documents, archives and programs sorted into zones, with the Downloads folder shown on the right](docs/images/overview.jpg)

*The images are made from the project's demo assets and show the Chinese interface; file names and layouts are examples.*

## 1. Features

### 1.1 Highlights

**Tabs: several zones share one spot on the desktop**

Drag a zone onto another zone's title bar to merge them. Hover over or click a tab to switch between documents, pictures and media; hold Shift and drag a tab to reorder it or split it back into its own zone.

![Tabs: documents, pictures and media merged into one zone, with the Pictures tab shown](docs/images/tabs.jpg)

**Peek: see the desktop in one keystroke and find any icon by name**

Press Ctrl+Alt+Space and all zones and desktop icons float above the current window, together with a search box. Type a name to find icons on the desktop and in zones (Chinese names can also be found by pinyin or initials), and press Enter to open one. Search results also show which zone each icon is in. Press Esc or click an empty area to go back.

![Search: typing jsb finds Notepad and shows that it is in the Shortcuts zone](docs/images/search.jpg)

**Folder zones: keep frequently used folders right on the desktop**

Turn a folder such as Downloads into a zone and see its files and pictures directly. Double-click a folder to go into it, and click any part of the path in the title bar to go back.

![Folder zone: browsing the 2026 folder under Pictures in the Downloads zone, with a clickable path in the title bar](docs/images/folder.jpg)

### 1.2 All features

- **Zones**: create translucent zones on the desktop and sort icons into them, including system icons such as This PC and Recycle Bin. Zones can be moved and resized freely and snap into place (while resizing you can see how many columns and rows fit), and they never overlap: drop one onto another and it moves to the nearest free spot. Double-click the title bar to roll a zone up; it expands again when the mouse moves over it. Zones docked to the bottom, left or right edge of the screen keep their title bar on that side and roll up toward that edge. Zones can be locked to prevent accidental changes, and they stay visible when you press Win+D to show the desktop
- **Tabs**: drop a zone onto another zone's title bar to merge them into one zone with tabs and save desktop space; click a tab or scroll over the tabs to switch. Hold Shift and drag a tab to reorder it, or drag it out of the title bar to split it off; the tab's context menu can also move it left or right or split it. Each tab keeps its own icons, appearance, sort order and rules
- **Tidy up**: sort desktop icons into zones by type (shortcuts, folders, documents, pictures, media, archives, programs and more) in one go; turn on automatic tidying to sort new downloads as they arrive; the rules can be edited
- **Folder zones**: a zone can show the contents of any folder, such as Downloads, without opening File Explorer; the title bar's context menu can copy the folder path
- **Works like the Windows desktop**: double-click to open (or switch to single-click in Settings), context menus, rename, delete, copy and paste, box selection, arrow keys and type-to-select all work as usual. Drag icons between zones, between a zone and the desktop, or between a zone and File Explorer; dropping onto a folder, a program or the Recycle Bin works just like in File Explorer. Icons that are not in a zone keep the Windows desktop arrangement and stay clear of the zones
- **Peek and search**: press Ctrl+Alt+Space (changeable in Settings) and zones and desktop icons float above the current window, together with a search box that first lists frequently used items and all icons. Type a name (Chinese names also match pinyin or initials) to find icons in zones and on the desktop, and press Enter to open one; press Esc, click an empty area or open an icon to go back
- **Privacy mode**: when sharing your screen, recording, or with people around, press Ctrl+Alt+P (or use the tray menu or the desktop context menu) to replace icons with same-colored blobs and blur names and zone titles; each of the three can be chosen separately. Pointing at an icon reveals it and pointing at a title bar reveals the zone title; you can also reveal them only while the desktop is in the foreground, or never
- **Double-click the desktop to hide**: double-click an empty spot on the desktop to hide or show icons and zones; choose whether to hide "Icons and zones", "Desktop icons only" or "Zones only"
- **Draw a zone**: drag with the left mouse button on an empty part of the desktop, then click "Create zone" or "Create folder zone…" next to the box to create a zone right there; dragging over icons only selects them, and holding Alt while dragging creates a zone and moves the enclosed icons into it
- **Your look**: zones use a frosted-glass effect that shows the wallpaper by default; each zone can have its own color, opacity, background effect (translucent, frosted glass or system acrylic), icon size, list view and sort order. List view spreads into several columns to fit the zone width, and details view lists date modified, type and size like File Explorer (click a column header to sort). Icon labels and shortcut arrows can be turned off in Settings
- **Multiple monitors and scaling**: zone layouts are remembered separately for each monitor setup and scaling level; when you unplug an external monitor, zones move to where you can see them, and they go back when you plug it in again
- **Backup and restore**: a backup is made automatically before tidying up or deleting a zone, and you can back up or export to a file at any time; undo mistakes with one click in Settings
- **Desktop context menu**: the desktop's right-click menu has a Partita entry for creating zones and folder zones, tidying up, choosing what double-click hides, and opening Settings
- **English and Chinese**: the interface follows the Windows display language: Simplified Chinese on Chinese systems and English on all others. You can also switch it in Settings → General → Display language
- **Automatic updates**: new versions are announced in the notification area without interrupting you; after you confirm, the update is downloaded, installed and restarted automatically
- **Safe to use**: zones only remember which icons belong to them and never move any files. After you exit Partita the desktop is exactly as before, and if the program closes unexpectedly the desktop icons come back automatically. For gaming or to save memory, turn off hardware acceleration in Settings
## 2. Install and uninstall
### 2.1 Install
Supports Windows 11 (64-bit). You can install it on Windows 10 at your own risk; it is not tested there and compatibility is not guaranteed.
1. Open the [releases page](https://github.com/mizepeng/partita/releases/latest) and download `MyDesktop-Setup-<version>.exe` (the installer keeps its original file name)
2. Run the installer and follow the steps. If you see "Windows protected your PC", click "More info" → "Run anyway". If it says "Setup was unable to create the directory", right-click the installer and choose "Run as administrator"; if that still fails, temporarily allow the installer in your security software and try again
3. After you click "Finish", Partita starts automatically and asks on first launch whether to tidy up the desktop. From then on its icon is in the notification area at the bottom right of the taskbar (it may be hidden under "^"); right-click the icon to create zones, open Settings or exit

The installer also takes care of the following, with nothing else to do:
- If the runtime Partita needs (Microsoft .NET 10 Desktop Runtime) is missing, it is downloaded and installed automatically (about 60 MB)
- Partita is added to the desktop context menu
- Start with Windows (you can untick this during setup, and turn it on or off later from the tray menu)
### 2.2 Uninstall
In "Settings → Apps → Installed apps", find "Partita" (called 「格律」 on Chinese Windows) and click "Uninstall". The desktop goes back to how it was. You will be asked whether to also delete your zone settings and backups; they are kept by default, so you can pick up where you left off after reinstalling.
## 3. Feedback and suggestions
Problems and ideas are welcome in [Issues](https://github.com/mizepeng/partita/issues/new/choose) (writing in English is fine). When reporting a problem, attach `app.log` from the data folder (Settings → About → Settings and log folder); it makes the cause much easier to find.

The source code is public only so that it can be read. **This is not an open-source project and code contributions (pull requests) are not accepted**: pull requests will be closed without being merged. Please share good ideas through an issue; if adopted, the author implements them. The code is copyrighted by the author and may not be copied, modified or redistributed without permission.
## 4. Credits
Thanks to everyone who reported problems, patiently helped track them down, or suggested good ideas. The list is in [THANKS.md](docs/THANKS.md) (in Chinese), and in the app under Settings → Credits.
