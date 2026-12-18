# Desktop release checklist

Keep the repository root layout intact, including `native/`, `python/`, `docs/` and `third-party/`. The deprecated standalone Python Browser stays on 2.2.0 and its download link remains pinned to that tag.

- Compile from a clean checkout with `native/build.ps1`. Recover the matching resources and package the executable using [the build instructions](NATIVE_BUILDING.md).
- Verify version metadata, bundled resource hashes and startup. Test an isolated library upgrade and confirm the normal web interface omits Tutorials.
- Keep executables, weights, caches, development homes, library data, accounts, credentials and tutorial recordings out of Git.
- For an approved release, attach `Refseek-Desktop.exe`, `README.txt` and `SHA256SUMS.txt` to the reviewed Desktop tag. Keep the source ZIP separate from the repository files.
- Check download hashes and documentation links. Use [the release notes](RELEASE_NOTES.md) to describe this Desktop build.
