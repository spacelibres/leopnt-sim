// EventSource retains its own last-event ID across transient reconnects.
self.addEventListener("message", ({ data: { url, types } }) => {
  const stream = new EventSource(url);
  for (const type of types) {
    stream.addEventListener(type, ({ data, lastEventId }) => {
      self.postMessage({ type, data, lastEventId });
    });
  }
  stream.onerror = () => {
    self.postMessage({ type: "disconnect", closed: stream.readyState === EventSource.CLOSED });
  };
}, { once: true });
