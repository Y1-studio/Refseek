# Refseek Desktop 2.5.0

**One Windows app for desktop and browser search.** Refseek Desktop is built in Rust and can also run a web server. Both interfaces use the same Desktop library, so you only need to index your files once.

**The standalone Python Browser is deprecated.** Its last release is [2.2.0](https://github.com/Y1-studio/Refseek/releases/tag/v2.2.0). For new installations, download [Refseek-Desktop.exe](https://github.com/Y1-studio/Refseek/releases/download/v2.5.0/Refseek-Desktop.exe) for Windows x64. You can still search from a browser using the Rust server.

## What changed since 2.2.0

- Find a file by name in Map, bookmark folders and PDFs, and narrow searches to selected folders.
- Search PDF pages by text or appearance. Open a video result and use **Jump to match** to reach an indexed scene.
- Schedule folder updates and keep searching while indexing runs in the background.
- Share selected folders through the built-in web server and control access by account.
- Library counts now use the correct singular and plural forms. Pixel labels are centered in buttons and aligned with checkboxes.

Photo Chat needs a separately configured model endpoint. Tutorials are off by default.

## Use Desktop as a web server

1. Open Desktop, choose the local library and index the folders you want to share. Close Desktop when indexing finishes.
2. In the folder containing the EXE, open PowerShell and run `.\Refseek-Desktop.exe --local --server`.
3. In **Server**, choose **Local network (HTTPS)**, select this PC's LAN address and choose **Shared folders**. Click **Save settings**.
4. Use **Manage accounts** to grant access to the folders each person needs. Click **Start**, then **Open web UI**. Keep Desktop running while you use the browser.

On first start, the server creates a local certificate. For another device, use the HTTPS address shown in Desktop and verify the certificate before signing in. For desktop-only use, open the EXE normally.

## Upgrade without losing your library

**Existing Rust Desktop users** — Close Refseek and back up the old EXE, the entire `data` folder and any separate library location. Replace only `Refseek-Desktop.exe` in its existing folder. Open the local library and check your folder counts and a familiar search before updating the index. Older PDFs may need an update for page search. Older whole-video entries may lack scene timestamps.

**Standalone Browser users** — Keep your 2.2.0 installation and back up its data. Desktop does not import the Python index, accounts or settings automatically. To switch, add the original folders to Desktop, index them and set up web access again. Keep the old installation until you have checked the new library.

To roll back, close Refseek and restore the matching EXE and data backup together.

[Desktop guide](https://github.com/Y1-studio/Refseek/blob/v2.5.0/docs/USER_GUIDE.md) · [Build instructions](https://github.com/Y1-studio/Refseek/blob/v2.5.0/docs/NATIVE_BUILDING.md)
