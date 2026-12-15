// window.api: what the page (renderer.js) uses to talk to the app.
{
  const { invoke } = window.__TAURI__.core;
  // Events carry their arguments as an array, e.g. log → [name, text].
  const on = (event, cb) => window.__TAURI__.event.listen(event, (e) => cb(...e.payload));
  window.api = {
    load: () => invoke('load'),
    save: (data) => invoke('save', { data }),
    start: (name) => invoke('start', { name }),
    stop: (name) => invoke('stop', { name }),
    restart: (name) => invoke('restart', { name }),
    test: () => invoke('test'),
    open: (url) => invoke('open', { url }),
    defaultTemplate: () => invoke('default_template'),
    lookupMod: (id, apiKey) => invoke('lookup_mod', { id, apiKey }),
    setOpenAtLogin: (on) => invoke('set_open_at_login', { on }),
    onOpenAtLogin: (cb) => on('openAtLogin', cb),
    onLog: (cb) => on('log', cb),
    onStatus: (cb) => on('status', cb),
  };
}
