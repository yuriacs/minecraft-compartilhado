// Controla a janela em Tauri pelo protocolo de depuracao do WebView2, para testes.
// A janela precisa ter sido aberta com
//   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<porta>
// Uso: node cdp.mjs <porta> eval "<expressao JS>"   (espera promises)
//      node cdp.mjs <porta> shot <arquivo.png>
const [port, cmd, arg] = process.argv.slice(2);
const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = pages.find((p) => p.type === 'page');
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener('open', r));
let id = 0;
const call = (method, params) => new Promise((resolve) => {
  const my = ++id;
  ws.addEventListener('message', function on(e) {
    const m = JSON.parse(e.data);
    if (m.id === my) { ws.removeEventListener('message', on); resolve(m); }
  });
  ws.send(JSON.stringify({ id: my, method, params }));
});
if (cmd === 'eval') {
  const r = await call('Runtime.evaluate', { expression: arg, awaitPromise: true, returnByValue: true });
  if (r.result?.exceptionDetails) { console.log('ERRO: ' + JSON.stringify(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text)); process.exitCode = 1; }
  else console.log(JSON.stringify(r.result?.result?.value));
} else if (cmd === 'shot') {
  const r = await call('Page.captureScreenshot', { format: 'png' });
  (await import('node:fs')).writeFileSync(arg, Buffer.from(r.result.data, 'base64'));
  console.log('ok');
}
ws.close();
