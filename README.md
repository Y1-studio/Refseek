# Refseek

Search your own art and reference folders with a description, an example image, or both. Refseek returns pictures from the folders you add. Searches run on your computer.

## Download for Windows

**[Download Refseek Desktop 2.5.0 for Windows x64](https://github.com/Y1-studio/Refseek/releases/download/v2.5.0/Refseek-Desktop.exe)** · [Release notes](https://github.com/Y1-studio/Refseek/releases/tag/v2.5.0)

Use the Rust desktop app on your PC or run it as a web server. Both interfaces search the same library. Download the EXE, put it in its own writable folder and double-click it to get started.

> **The standalone Python Browser is deprecated.** Browser access continues through Rust Desktop. The [legacy 2.2.0 download](https://github.com/Y1-studio/Refseek/releases/download/v2.2.0/Refseek-Browser.exe) is available for existing users. Keep your old installation and data until you have reindexed your folders and set up accounts in Desktop. The Python index and accounts are separate.

Leave several gigabytes of disk space for the included resources. Loading takes time, particularly on the first launch. Refseek tries compatible NVIDIA CUDA devices, then Vulkan graphics, then CPU. It uses the graphics drivers already on your computer.

## Start searching

1. Open **Library** in Desktop.
2. Add a folder of pictures and start indexing. This creates a searchable catalogue without moving your originals.
3. Open **Search**. Describe a picture, choose a reference image, or use both.
4. Click **Search library**, then open a result to preview it.

With a reference image, choose what to match: **Similarity**, **Subject**, **Style**, **Pose**, **Viewpoint**, **Composition**, **Color**, or **Lighting**. For example, Style asks for pictures drawn or painted like the reference, including pictures of different subjects.

Style starts with the **Contrastive style adapter**. Style and pose matches are approximate; the subject and background still influence the results. Pose matching uses image embeddings, without a joint detector. The style adapters were fitted on 12,940 images from 84 artists, but the full-data exports and their transfer to the bundled Q8 model still need evaluation on new collections.

Use **+ Want** for more descriptions. Add a negative image to push similar results down, exclude concepts, or limit the folders searched. You can search saved work while indexing continues. In the preview, arrow keys move between pictures without resizing the window.

Both editions offer **Include / Skip** rules in an expandable folder tree, a shortcut to search only a picture's folder, and an **Index dimensions** setting. New libraries default to 768 dimensions. Existing libraries keep their saved dimension. The trained Style methods retain full vectors at smaller search dimensions.

## Use the Rust web server

Choose the local library and index your folders first. Close Desktop, open PowerShell in the folder containing the EXE and run this command.

~~~powershell
.\Refseek-Desktop.exe --local --server
~~~

In **Server**, choose **Local network (HTTPS)**, select the LAN address and **Shared folders**, then click **Save settings**. Use **Manage accounts** to grant folder access. Click **Start** and **Open web UI**. Keep Desktop running while using the web interface.

See [server setup and upgrade instructions](docs/RELEASE_NOTES.md).

## Desktop 2.5.0

- Use Map to find files by name and limit a search to a folder. Bookmark folders and PDF files for later.
- Search scanned pages and indexed video scenes. Open a result to read the page or jump to the matching moment.
- Choose a local library or connect to a configured server. Hosting is optional. Photo Chat requires a separately configured model server.
- Tutorials are disabled in the standard build. No private guide recordings are included.

See [release notes and upgrade checks](docs/RELEASE_NOTES.md).

## Indexing improvements introduced in 2.2

**Faster folder updates:** saved paths, sizes and modification times let unchanged files skip reading, resizing and embedding. Refseek still scans directories to find new or removed files. Use **Verify file contents** when an edit may have preserved both the size and modification time.

**Remembered indexing choices:** both editions start with images selected and two CPU preparation workers. Change the file types or worker count and Refseek remembers them. Image preparation runs ahead of model inference through a bounded queue. Desktop includes an optimized resize path; Browser overlaps two embedding requests.

**Safer saved work:** completed files are checkpointed. Failed or cancelled replacements keep previous vectors, incomplete scans cannot publish removals, and snapshot verification protects publication and cleanup. An unchanged update leaves both saved catalogs intact.

Read the [2.2.0 release notes](docs/RELEASE_NOTES-2.2.0.md) for the complete changes, upgrade steps and verification limits. The bundled models and trained style weights are unchanged.

## Updates and saved libraries

Close both apps and back up the full `data` folder, any separate library location and the existing executables. Replace only the executable for the edition you are upgrading. Keep the existing folder structure and verify your library before making changes.

Put both EXEs beside the same `data` folder. The desktop app uses `data/library` for its index. Browser uses `data/browser` for its index and accounts, with `.env` at `data/.env`. The two catalogues are independent, even when they search the same pictures. Browser can move an older portable library into this layout without reindexing.

## Guides and source

| Edition | Using the app | Building it |
| --- | --- | --- |
| Desktop | [Artist's guide](docs/USER_GUIDE.md) | [Rust source](native/README.md) and [build instructions](docs/NATIVE_BUILDING.md) |
| Legacy Browser (deprecated) | [Browser guide](docs/PYTHON_GUIDE.md) | [Python source and build instructions](python/README.md) |

`native/` and `python/` contain the application code. `docs/` contains guides. Model weights, runtime binaries and trained adapter files are recovered from a matching release when building; they aren't stored in Git. The downloads are Windows x64 apps. This release has no Linux AppImage.

See the [third-party notices](THIRD_PARTY_NOTICES.md) and [publishing instructions](docs/PUBLISHING.md). No project-wide source license has been selected. Third-party components retain their own terms.
