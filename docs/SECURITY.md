# Security Architecture

## Isolation Boundaries
1. **Engine Process Isolation:** All untrusted HTML, CSS, JavaScript, WebAssembly, media decoding, and network I/O execute inside Gecko's Fission sandboxed content/RDD/socket processes.
2. **UI Privilege Separation:** The Rust Main Process holds local storage (bookmarks, history, settings, session metadata) and OS dialogs; web pages cannot invoke Rust core APIs or access local files directly.
3. **IPC Hardening:** Messages between the Gecko Engine Process and Rust Main Process use explicit typed schemas; URL navigation, file pickers, permission prompts, and external URI launches are mediated by Rust policy checks and explicit user consent.
4. **Profile & Private Browsing Isolation:** Separate profile directories (`AetherBrowser`) and Gecko `userContextId` / private-browsing container attributes isolate cookies, cache, and site storage.
5. **Transport & Certificates:** Uses Gecko's Necko/NSS TLS stack without disabling certificate validation or mixed-content protections, plus HTTPS-Only mode and Total Cookie Protection (`cookieBehavior = 5`).
6. **Zero-Telemetry & Integrated Adblocking:** Disables Mozilla Telemetry, Data Reporting, Normandy, Shield Studies, Pocket, network/DNS prefetching, and `navigator.sendBeacon` in `engine/gecko/app/defaults/preferences/prefs.js`, sends Global Privacy Control (`privacy.globalprivacycontrol.enabled`) and Do Not Track headers, and enforces bundled EasyList/EasyPrivacy/Peter Lowe + user custom filter rules via Gecko's `http-on-modify-request` observer.
