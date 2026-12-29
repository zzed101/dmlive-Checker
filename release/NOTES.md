## Automatic extraction and download recovery

- Changing **Extract downloads** now updates unfinished transfers, including queued jobs and retries. Explicit choices made from a job’s context menu take priority.
- To unpack completed ZIPs, select them on **Downloads**, right-click and choose **Extract saved ZIPs and keep originals**. This works offline and never deletes the originals.
- Windows automatically retries a timed-out transfer up to twice with fewer connections. It rechecks the server’s file identifier before reusing partial data. If a job already shows **Error**, select it and click **Retry**.
- Fixed handling of large download ranges on 32-bit Windows.

Enabling **Delete ZIP after extraction** only authorizes deletion for new downloads. Existing ZIPs are preserved. Close the app before upgrading. Installers are unsigned.
