// Thin wrapper around fetch that adds the browser time zone and turns error
// responses into Error objects carrying the server message.

export const env = {
  tz: (() => {
    try {
      return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
    } catch {
      return 'UTC';
    }
  })(),
};

function buildUrl(path, query) {
  const url = new URL(path, window.location.origin);
  if (query) {
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined && value !== null && value !== '') {
        url.searchParams.set(key, String(value));
      }
    }
  }
  return url;
}

export async function api(path, { method = 'GET', body, query } = {}) {
  const url = buildUrl(path, query);
  const init = { method, headers: {} };
  if (body !== undefined) {
    init.headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  const response = await fetch(url, init);
  const text = await response.text();
  let data = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = text;
    }
  }
  if (!response.ok) {
    const message = (data && typeof data === 'object' && data.error) || `Request failed (${response.status})`;
    const error = new Error(message);
    error.status = response.status;
    throw error;
  }
  return data;
}

export async function apiText(path, { method = 'GET', body, query, contentType = 'text/plain' } = {}) {
  const url = buildUrl(path, query);
  const init = { method, headers: {} };
  if (body !== undefined) {
    init.headers['Content-Type'] = contentType;
    init.body = body;
  }
  const response = await fetch(url, init);
  const text = await response.text();
  if (!response.ok) {
    let message = `Request failed (${response.status})`;
    try {
      const parsed = JSON.parse(text);
      if (parsed && parsed.error) message = parsed.error;
    } catch {
      // Keep the generic message.
    }
    const error = new Error(message);
    error.status = response.status;
    throw error;
  }
  return text;
}

// Starts a native browser download from a server URL. The server answers with
// Content-Disposition: attachment and a known Content-Length, so Android Chrome
// hands the file to its download manager and stores real size metadata. Blob
// downloads can show up as 0 bytes in Android file pickers.
export function triggerDownload(url, filename) {
  const anchor = document.createElement('a');
  anchor.href = url;
  if (filename) anchor.download = filename;
  anchor.rel = 'noopener';
  anchor.style.display = 'none';
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
}
