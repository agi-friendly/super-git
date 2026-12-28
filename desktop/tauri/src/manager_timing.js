// Injected before the bridge only in timed, hidden Manager Practice.
// Return the original promise. Timing must not serialize independent work,
// wait for its own acknowledgements, or observe arguments and results.
(() => {
  const send = data => {
    try {
      void window.__TAURI_INTERNALS__.invoke("report", { data: "SGM1 " + data }).catch(() => {});
    } catch { /* A diagnostic failure must never approve or retry a call. */ }
  };
  Object.defineProperty(window, "__managerStage", {
    value: name => send("stage 0 " + name + " mark"),
  });
  let next = 0;
  Object.defineProperty(window, "__managerWrap", {
    configurable: true,
    value: raw => (name, args) => {
      if (name === "report") return raw(name, args);
      const event = "invoke " + (++next) + " " + name + " ";
      send(event + "start");
      try {
        const call = raw(name, args);
        call.then(() => send(event + "ok"), () => send(event + "error"));
        return call;
      } catch (error) {
        send(event + "error");
        throw error;
      }
    },
  });
})();
