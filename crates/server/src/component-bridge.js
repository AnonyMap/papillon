(() => {
  const channel = new MessageChannel(), port = channel.port1;
  let values, callback;
  window.Appian = { Component: {
    onNewValue(fn) { callback = fn; if (values) fn(values); },
    saveValue(name, value) { port.postMessage({ kind: 'save', name, value }); },
    setValidations(messages) { port.postMessage({ kind: 'validate', messages }); },
    getAllowedDomains() { return []; },
    setHeight(height) { port.postMessage({ kind: 'height', height }); }
  } };
  port.onmessage = e => { values = e.data; callback?.(values); };
  parent.postMessage('papillon-component', '*', [channel.port2]);
})();
