// Trunk initializer (index.html: data-initializer): shows how much of the app has downloaded
// and offers a retry when the download stalls or fails, instead of an endless "Loading".
//
// Trunk reports `total` as the uncompressed .wasm size it built, so the percentage stays right
// when the server sends the file gzip or brotli compressed. Trunk does not notice a download that
// stops part way, so a watchdog does: no new bytes for STALL_MS means stalled.
//
// Everything is written with textContent (never innerHTML). The page's CSP allows this module
// as a 'self' script; it adds no inline script.

const LOADING_ID = "figcraft_loading";
const STALL_MS = 20000;
const MB = 1000 * 1000;

function mb(bytes) {
  return (bytes / MB).toFixed(1);
}

export default function figcraftLoader() {
  const root = document.getElementById(LOADING_ID);
  let status, bar, fill, retry;
  let lastBytes = 0;
  let lastChange = 0;
  let downloading = false;
  let watchdog = 0;

  function build() {
    if (!root || status) return;
    root.textContent = "";
    status = document.createElement("p");
    status.className = "fc-load-status";
    status.setAttribute("role", "status");
    status.setAttribute("aria-live", "polite");
    status.textContent = "Loading FigCraft…";
    bar = document.createElement("div");
    bar.className = "fc-load-bar";
    bar.setAttribute("role", "progressbar");
    bar.setAttribute("aria-label", "Downloading FigCraft");
    bar.setAttribute("aria-valuemin", "0");
    bar.setAttribute("aria-valuemax", "100");
    fill = document.createElement("div");
    fill.className = "fc-load-fill";
    bar.appendChild(fill);
    retry = document.createElement("button");
    retry.type = "button";
    retry.className = "fc-load-retry";
    retry.textContent = "Try again";
    retry.hidden = true;
    retry.addEventListener("click", () => window.location.reload());
    root.append(status, bar, retry);
  }

  function stopWatchdog() {
    if (watchdog) {
      clearInterval(watchdog);
      watchdog = 0;
    }
  }

  function fail(message) {
    stopWatchdog();
    downloading = false;
    if (!root) return;
    build();
    root.classList.add("fc-load-failed");
    status.textContent = message;
    retry.hidden = false;
    retry.focus();
  }

  return {
    onStart() {
      build();
      downloading = true;
      lastChange = Date.now();
      watchdog = setInterval(() => {
        if (!downloading) return;
        if (Date.now() - lastChange < STALL_MS) return;
        fail(navigator.onLine === false
          ? "You're offline. Reconnect, then try again."
          : `The download stopped at ${mb(lastBytes)} MB. Check your connection, then try again.`);
      }, 1000);
    },

    onProgress({ current, total }) {
      if (!downloading || !status) return;
      if (current !== lastBytes) {
        lastBytes = current;
        lastChange = Date.now();
      }
      if (total > 0) {
        const pct = Math.min(100, Math.floor((current / total) * 100));
        fill.style.width = pct + "%";
        bar.setAttribute("aria-valuenow", String(pct));
        status.textContent = current >= total
          ? "Starting FigCraft…"
          : `Downloading FigCraft… ${pct}% (${mb(current)} of ${mb(total)} MB)`;
      } else {
        status.textContent = `Downloading FigCraft… ${mb(current)} MB`;
      }
      if (total > 0 && current >= total) {
        downloading = false;
        stopWatchdog();
      }
    },

    onComplete() {
      downloading = false;
      stopWatchdog();
    },

    onSuccess() {
      // The app removes the loading element once it has started (web.rs).
    },

    onFailure(error) {
      console.error("FigCraft failed to load:", error);
      fail(navigator.onLine === false
        ? "You're offline. Reconnect, then try again."
        : "FigCraft couldn't load. Check your connection, then try again.");
    },
  };
}
