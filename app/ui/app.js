// Janela do Minecraft Compartilhado.
// Toda a logica do servidor fica no nucleo (mcc.exe); esta janela so mostra o
// estado, abre os dialogos e repassa as escolhas, como a janela antiga fazia.
'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

let LANG = 'pt';
const T = (pt, en) => (LANG === 'en' ? en : pt);
const $ = (id) => document.getElementById(id);

// ---------------------------------------------------------------- estado

const S = {
  kind: null,          // 'status' | 'saves' | 'versions' | 'sync' | 'inspect' | 'host' | 'save' | 'maint'
  phase: null,         // do host: 'sync' | 'running' | 'ready' | 'saving'
  status: null,        // ultimo @@STATUS@@
  saves: null, versions: null, pack: null, packPath: '',
  after: null,         // o que abrir quando uma consulta silenciosa terminar
  quietLines: [],
  address: '', reserve: '',
  stopping: false, closeWhenDone: false,
  maintTitle: '', maintDetail: '',
  primary: null, secondary: null,
  players: [],
  idle: 0,
};
const QUIET = ['status', 'saves', 'versions', 'sync', 'inspect'];
const busy = () => S.kind !== null;
const canMaintain = () => {
  const st = S.status;
  return !busy() && st && !st.trava && !st.pendente && !st.rodandoAqui;
};

const typeName = (t) => ({ fabric: 'Fabric', neoforge: 'NeoForge', forge: 'Forge' })[t] || 'Paper';

// ---------------------------------------------------------------- dialogos

const fundo = $('fundo');
const caixa = $('caixa');
const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

// Abre um dialogo. botoes: [{ texto, valor, classe, esquerda }]. Devolve o valor do botao.
function dialogo(html, botoes, aoAbrir) {
  return new Promise((resolve) => {
    caixa.innerHTML = html + '<div class="rodape"></div>';
    const rodape = caixa.querySelector('.rodape');
    const fechar = (valor) => { fundo.hidden = true; document.removeEventListener('keydown', tecla); resolve(valor); };
    for (const b of botoes) {
      const el = document.createElement('button');
      el.className = 'botao ' + (b.classe || '') + (b.esquerda ? ' esquerda' : '');
      el.textContent = b.texto;
      if (b.id) el.id = b.id;
      el.onclick = () => (b.antes && b.antes() === false ? null : fechar(b.valor));
      rodape.appendChild(el);
    }
    const tecla = (e) => { if (e.key === 'Escape') fechar(null); };
    document.addEventListener('keydown', tecla);
    fundo.hidden = false;
    if (aoAbrir) aoAbrir(caixa);
    const foco = caixa.querySelector('input, select');
    (foco || rodape.lastChild).focus();
  });
}

const avisar = (texto, titulo) =>
  dialogo(`${titulo ? `<h2>${esc(titulo)}</h2>` : ''}<p>${esc(texto)}</p>`, [{ texto: 'OK', valor: true, classe: 'verde' }]);

const perguntar = (texto, sim, nao) =>
  dialogo(`<p>${esc(texto)}</p>`, [
    { texto: nao || T('Não', 'No'), valor: false },
    { texto: sim || T('Sim', 'Yes'), valor: true, classe: 'verde' },
  ]).then((v) => v === true);

// ---------------------------------------------------------------- log

const logEl = $('log');
function log(text) {
  logEl.textContent += text.replace(/\x1B\[[0-9;?]*[A-Za-z]/g, '') + '\n';
  if (logEl.textContent.length > 400000) logEl.textContent = logEl.textContent.slice(-200000);
  logEl.scrollTop = logEl.scrollHeight;
}
const clearLog = () => { logEl.textContent = ''; };

// ---------------------------------------------------------------- nucleo

async function start(kind, args = []) {
  if (busy()) return false;
  S.kind = kind;
  S.phase = kind === 'host' ? 'sync' : null;
  S.stopping = false;
  S.quietLines = [];
  if (kind === 'host') { S.players = []; drawPlayers(); }
  render();
  try {
    await invoke('iniciar', { args });
    return true;
  } catch (e) {
    S.kind = null;
    log(String(e));
    render();
    return false;
  }
}

const send = (texto) => invoke('enviar', { texto }).catch(() => {});

async function receive(line) {
  if (line.startsWith('@@')) {
    const parts = line.slice(2).split('@@');
    const rest = () => parts.slice(1).join('@@');
    switch (parts[0]) {
      case 'STATUS': S.status = JSON.parse(rest()); break;
      case 'PACK': S.pack = JSON.parse(rest()); break;
      case 'VERSIONS': S.versions = JSON.parse(rest()); break;
      case 'SAVES': S.saves = JSON.parse(rest()); break;
      case 'STATE':
        S.phase = parts[1];
        if (parts[1] === 'running') { S.address = parts[2] || ''; S.reserve = parts[3] || ''; }
        break;
      case 'ASK': send((await ask(parts[1], parts[2])) ? 's' : 'n'); break;
    }
    render();
    return;
  }
  if (QUIET.includes(S.kind)) { S.quietLines.push(line); return; }
  log(line);
  // o servidor escreve "Done (12.3s)!" quando o mundo terminou de carregar
  if (S.kind === 'host' && S.phase === 'running' && /\]: Done \(/.test(line)) {
    S.phase = 'ready';
    $('whitelist').checked = await invoke('whitelist_ligada');
    render();
  }
  if (S.kind === 'host') watchPlayers(line);
}

function ask(code, arg) {
  const textos = {
    eula: T('Para rodar o servidor é preciso aceitar a licença (EULA) do Minecraft:\nhttps://aka.ms/MinecraftEULA\n\nVocê leu e aceita a EULA?',
            'To run the server you need to accept the Minecraft license (EULA):\nhttps://aka.ms/MinecraftEULA\n\nHave you read and do you accept the EULA?'),
    'descartar-local': T('Existem alterações neste PC que não estão no GitHub (a lista está no quadro de mensagens).\n\nDescartar essas alterações e usar a versão do GitHub?',
                         "There are changes on this PC that aren't on GitHub (the list is in the message box).\n\nDiscard these changes and use the version on GitHub?"),
    'descartar-superada': T('Sua última sessão não foi salva e outra pessoa já hosteou depois.\n\nO progresso que ficou só neste PC precisa ser descartado para continuar. Descartar?',
                            "Your last session wasn't saved and someone else has hosted since.\n\nThe progress left only on this PC has to be discarded to continue. Discard it?"),
    assumir: T(`Assumir vai usar o último backup do mundo.\nO que ${arg} jogou depois dele será perdido.\n\nAssumir mesmo assim?`,
               `Taking over uses the world's latest backup.\nWhatever ${arg} played after it will be lost.\n\nTake over anyway?`),
  };
  return perguntar(textos[code] || T(`Confirmar (${code})?`, `Confirm (${code})?`));
}

async function finished(code) {
  const kind = S.kind;
  S.kind = null; S.phase = null; S.stopping = false;
  if (kind === 'status') {
    if (code !== 0) { S.status = null; S.quietLines.filter((l) => l.trim()).forEach(log); }
    render();
  } else if (QUIET.includes(kind)) {
    render();
    const after = S.after; S.after = null;
    if (code !== 0) {
      S.quietLines.filter((l) => l.trim()).forEach(log);
      log(T('Não consegui concluir a consulta. Veja a mensagem acima.', "Couldn't complete the check. See the message above."));
    } else if (after === 'restore' && S.saves) restoreDialog();
    else if (after === 'prune' && S.saves) pruneDialog();
    else if (after === 'server' && S.versions) serverDialog();
    else if (after === 'copymods') copyMods();
    else if (after === 'pack' && S.pack) packDialog();
  } else {
    log('');
    if (S.closeWhenDone) { invoke('sair'); return; }
    if (S.exitAfter) {
      S.exitAfter = false;
      if (code === 0) { invoke('sair'); return; }
    }
    start('status', ['-Status']);   // mostra o resultado real depois de hostear/salvar
  }
}

listen('nucleo', (e) => {
  const p = e.payload;
  if (p.tipo === 'linha') receive(p.texto);
  else finished(p.codigo);
});

// ---------------------------------------------------------------- tela

function render() {
  let dot = 'cinza', title = '', detail = '', address = null;
  let primary = null, primaryText = null, primaryClass = 'verde', primaryOn = true;
  let secondary = null, secondaryText = null;
  const st = S.status;

  if (S.kind === 'host') {
    if (S.phase === 'sync') {
      dot = 'amarelo'; title = T('Preparando o servidor...', 'Preparing the server...');
      detail = T('Baixando o mundo mais recente e reservando o servidor para você.', 'Downloading the latest world and reserving the server for you.');
      primaryText = T('Aguarde...', 'Please wait...'); primaryOn = false;
    } else if (S.phase === 'running' || S.phase === 'ready') {
      const ready = S.phase === 'ready';
      dot = ready ? 'verde' : 'amarelo';
      title = ready ? T('Você está hosteando', "You're hosting") : T('Carregando o mundo...', 'Loading the world...');
      detail = ready
        ? T('Passe o endereço abaixo para seus amigos. Você mesmo entra por: localhost', 'Give the address below to your friends. You join through: localhost')
        : T('O Minecraft está iniciando. Leva cerca de meio minuto.', 'Minecraft is starting. It takes about half a minute.');
      if (ready && S.reserve) detail += T(`\nSe algum amigo não conseguir conectar, o endereço reserva é: ${S.reserve}`, `\nIf a friend can't connect, the backup address is: ${S.reserve}`);
      address = S.address;
      primary = 'stop'; primaryText = T('Parar e salvar', 'Stop and save'); primaryClass = 'vermelho';
    } else if (S.phase === 'saving') {
      dot = 'amarelo'; title = T('Salvando o mundo no GitHub...', 'Saving the world to GitHub...');
      detail = T('Não feche esta janela nem desligue o PC até terminar.', "Don't close this window or turn off the PC until it finishes.");
      primaryText = T('Salvando...', 'Saving...'); primaryOn = false;
    }
    if (S.stopping && S.phase !== 'saving') {
      title = T('Fechando o servidor...', 'Closing the server...'); detail = T('Gravando o mundo no disco.', 'Writing the world to disk.');
      primaryText = T('Parando...', 'Stopping...'); primaryOn = false; primary = null;
    }
  } else if (S.kind === 'save') {
    dot = 'amarelo'; title = T('Enviando o mundo para o GitHub...', 'Uploading the world to GitHub...');
    detail = T('Não feche esta janela até terminar.', "Don't close this window until it finishes.");
    primaryText = T('Enviando...', 'Uploading...'); primaryOn = false;
  } else if (S.kind === 'maint') {
    dot = 'amarelo'; title = S.maintTitle; detail = S.maintDetail;
    primaryText = T('Aguarde...', 'Please wait...'); primaryOn = false;
  } else if (!st) {
    if (busy()) {
      title = T('Verificando o servidor...', 'Checking the server...'); detail = T('Consultando o GitHub.', 'Checking GitHub.');
    } else {
      dot = 'vermelho'; title = T('Não consegui verificar o servidor', "Couldn't check the server");
      detail = T('Confira a internet e o acesso ao repositório (detalhes no quadro abaixo) e clique em Atualizar.', 'Check your internet and your access to the repository (details in the box below) and click Refresh.');
    }
    primaryText = T('Hostear servidor', 'Host server'); primaryOn = false;
  } else if (st.rodandoAqui) {
    dot = 'verde'; title = T('O servidor já está aberto neste PC', 'The server is already open on this PC');
    detail = T('Ele está rodando em outra janela. Feche por lá (digitando stop) para poder usar esta.', "It's running in another window. Close it there (by typing stop) to use this one.");
    if (st.trava) address = st.trava.endereco;
    primaryText = T('Hostear servidor', 'Host server'); primaryOn = false;
  } else if (st.pendente) {
    dot = 'amarelo'; title = T('Sua última sessão não foi enviada', "Your last session wasn't uploaded");
    detail = T('O mundo que você jogou está salvo só neste PC. Envie agora, ou continue hosteando de onde parou.', 'The world you played is saved only on this PC. Upload it now, or keep hosting from where you stopped.');
    primary = 'save'; primaryText = T('Enviar mundo agora', 'Upload world now');
    secondary = 'host'; secondaryText = T('Continuar hosteando', 'Keep hosting');
  } else if (st.trava && st.trava.host !== st.eu) {
    const h = st.trava.host;
    dot = 'verde'; title = T(`${h} está hosteando`, `${h} is hosting`);
    address = st.trava.endereco;
    detail = address
      ? T(`Desde ${st.trava.desde}. Entre no Minecraft pelo endereço abaixo.`, `Since ${st.trava.desde}. Join in Minecraft using the address below.`)
      : T(`Desde ${st.trava.desde}. Peça o endereço para ${h}.`, `Since ${st.trava.desde}. Ask ${h} for the address.`);
    if (st.trava.reserva) detail += T(` Se não conectar, tente: ${st.trava.reserva}`, ` If that doesn't connect, try: ${st.trava.reserva}`);
    if (st.semSinal) {
      dot = 'amarelo'; title = T(`${h} pode ter caído`, `${h} may have dropped`);
      detail = T(`Sem sinal há ${st.semSinalMin} min (o normal é um a cada ${st.backupMin} min). Se o servidor não responde, você pode assumir: perde-se só o que foi jogado depois do último backup.`,
                 `No signal for ${st.semSinalMin} min (normally one every ${st.backupMin} min). If the server isn't responding, you can take over: only what was played after the latest backup is lost.`);
    } else if (st.semSinalMin != null) {
      detail += T(` Último sinal há ${st.semSinalMin} min.`, ` Last signal ${st.semSinalMin} min ago.`);
    }
    secondary = 'force'; secondaryText = T('Assumir o servidor', 'Take over the server');
  } else if (st.trava) {
    dot = 'amarelo'; title = T('O servidor está reservado no seu nome', 'The server is reserved in your name');
    detail = T('Uma sessão sua em outro PC não foi encerrada. Você pode hostear daqui a partir do último mundo salvo.', "A session of yours on another PC wasn't closed. You can host from here, starting from the latest saved world.");
    primary = 'host'; primaryText = T('Hostear servidor', 'Host server');
  } else {
    title = T('Ninguém está hosteando', 'Nobody is hosting');
    detail = T('Clique em Hostear servidor para abrir o mundo para o grupo.', 'Click Host server to open the world for the group.');
    if (st.versaoMinecraft) {
      let k = typeName(st.tipoServidor);
      if (st.tipoServidor && st.tipoServidor !== 'paper') k += ' (mods)';
      detail += T(`\nServidor: ${k}, Minecraft ${st.versaoMinecraft}. Memória neste PC: ${st.memoria}.`, `\nServer: ${k}, Minecraft ${st.versaoMinecraft}. Memory on this PC: ${st.memoria}.`);
    }
    primary = 'host'; primaryText = T('Hostear servidor', 'Host server');
  }
  if (QUIET.includes(S.kind)) primaryOn = false;

  $('ponto').className = 'ponto ' + dot;
  $('titulo').textContent = title;
  $('detalhe').textContent = detail;
  $('linhaEndereco').hidden = !address;
  $('endereco').textContent = address || '';

  S.primary = primary; S.secondary = secondary;
  const p = $('primario');
  p.hidden = !primaryText; p.textContent = primaryText || ''; p.disabled = !primaryOn; p.className = 'botao ' + primaryClass;
  const s = $('secundario');
  s.hidden = !secondaryText; s.textContent = secondaryText || ''; s.disabled = busy();

  $('atualizar').disabled = busy();
  $('opcoes').disabled = busy();
  $('opcoes').textContent = st && st.versaoNova ? T('Opções ▾  (atualização)', 'Options ▾  (update)') : T('Opções ▾', 'Options ▾');
  const up = S.kind === 'host' && (S.phase === 'running' || S.phase === 'ready') && !S.stopping;
  $('comando').disabled = !up; $('enviar').disabled = !up;
  $('jogadores').hidden = !up;
  if (busy()) $('menu').hidden = true;
}

// ---------------------------------------------------------------- jogadores

function drawPlayers() {
  $('tituloJogadores').textContent = T(`Jogadores online (${S.players.length})`, `Players online (${S.players.length})`);
  const ul = $('listaJogadores');
  ul.innerHTML = '';
  for (const name of S.players) {
    const li = document.createElement('li');
    li.textContent = name;
    li.onclick = () => { $('nick').value = name; ul.querySelectorAll('li').forEach((x) => x.classList.toggle('escolhido', x === li)); };
    ul.appendChild(li);
  }
}

function watchPlayers(line) {
  let m;
  if ((m = line.match(/\]: (\S+) joined the game$/))) { if (!S.players.includes(m[1])) S.players.push(m[1]); }
  else if ((m = line.match(/\]: (\S+) left the game$/))) S.players = S.players.filter((p) => p !== m[1]);
  else if ((m = line.match(/There are \d+ of a max of \d+ players online:(.*)$/))) S.players = m[1].split(',').map((s) => s.trim()).filter(Boolean);
  else return;
  drawPlayers();
}

function playerCommand(template) {
  const nick = $('nick').value.trim();
  if (!/^[.\w]{2,32}$/.test(nick)) {
    avisar(T('Digite o nick do jogador, ou clique nele na lista de quem está online.', "Type the player's nickname, or click it in the list of who's online."));
    return;
  }
  const command = template.replace('{0}', nick);
  log('> ' + command);
  send(command);
}

// ---------------------------------------------------------------- acoes

function act(action) {
  if (action === 'host') { clearLog(); start('host'); }
  else if (action === 'force') { clearLog(); start('host', ['-Force']); }
  else if (action === 'save') { clearLog(); start('save', ['-SaveOnly']); }
  else if (action === 'stop') { S.stopping = true; send('stop'); render(); }
}

function sendCommand() {
  const command = $('comando').value.trim().replace(/^\/+/, '');
  if (!command) return;
  log('> ' + command);
  if (command === 'stop') act('stop'); else send(command);
  $('comando').value = '';
}

function maint(title, detail, args) {
  S.maintTitle = title; S.maintDetail = detail;
  clearLog();
  return start('maint', args);
}

async function needClosed() {
  if (canMaintain()) return true;
  await avisar(T('Isso só pode ser feito com o servidor fechado e sem nada pendente para enviar neste PC.', 'This can only be done with the server closed and nothing pending to upload on this PC.'));
  return false;
}

const quiet = (kind, after, args) => { S.after = after; start(kind, args); };

// ---------------------------------------------------------------- menu Opções

function menuItems() {
  const st = S.status || {};
  const modded = st.tipoServidor && st.tipoServidor !== 'paper';
  const items = [
    [modded ? T('Mods do servidor...', 'Server mods...') : T('Plugins do servidor...', 'Server plugins...'), addonsDialog, true],
    [T('Importar modpack (.zip ou .mrpack)...', 'Import modpack (.zip or .mrpack)...'), pickPack, true],
    [T('Tipo de servidor e versão do Minecraft...', 'Server type and Minecraft version...'), async () => { if (await needClosed()) { S.versions = null; quiet('versions', 'server', ['-ListVersions']); } }, true],
    [T('Ajustes deste PC (memória, idioma)...', 'Settings for this PC (memory, language)...'), () => S.status && localDialog(), false],
  ];
  if (modded) items.push([T('Mods para jogar neste PC...', 'Mods to play on this PC...'), () => S.status && clientModsDialog(), false]);
  items.push('-');
  items.push([T('Restaurar um save anterior...', 'Restore a previous save...'), async () => { if (await needClosed()) { S.saves = null; quiet('saves', 'restore', ['-ListSaves']); } }, true]);
  items.push([T('Compactar o histórico de saves...', 'Compact the save history...'), async () => { if (await needClosed()) { S.saves = null; quiet('saves', 'prune', ['-ListSaves']); } }, true]);
  items.push('-');
  items.push([st.discord ? T('Avisos no Discord: ligados...', 'Discord notifications: on...') : T('Ligar avisos no Discord...', 'Turn on Discord notifications...'), discordDialog, true]);
  items.push([st.tunel ? T('Conexão por túnel: ligada...', 'Tunnel connection: on...') : T('Conexão por túnel (sem Radmin)...', 'Tunnel connection (no Radmin)...'), tunnelDialog, true]);
  items.push([st.direta ? T('Conexão direta: ligada...', 'Direct connection: on...') : T('Conexão direta (porta no roteador)...', 'Direct connection (router port)...'), directDialog, true]);
  if (st.versaoNova) {
    items.push('-');
    items.push([T(`Atualizar o programa para a versão ${st.versaoNova}...`, `Update the program to version ${st.versaoNova}...`), updateDialog, false, 'destaque']);
  }
  return items;
}

function openMenu() {
  const menu = $('menu');
  if (!menu.hidden) { menu.hidden = true; return; }
  menu.innerHTML = '';
  for (const item of menuItems()) {
    if (item === '-') { menu.appendChild(document.createElement('hr')); continue; }
    const [text, fn, group, cls] = item;
    const b = document.createElement('button');
    b.textContent = text;
    if (cls) b.className = cls;
    b.onclick = async () => { menu.hidden = true; if (group && !(await needClosed())) return; fn(); };
    menu.appendChild(b);
  }
  menu.hidden = false;
}
document.addEventListener('click', (e) => { if (!e.target.closest('.menu-caixa')) $('menu').hidden = true; });

// ---- Discord

async function discordDialog() {
  const on = S.status && S.status.discord;
  const r = await dialogo(
    `<h2>${T('Avisos no Discord', 'Discord notifications')}</h2>
     <p>${esc(T('Cole aqui o link do webhook do canal onde os avisos devem aparecer.\n\nNo Discord: Editar canal > Integrações > Webhooks > Novo webhook > Copiar URL do webhook.',
                'Paste here the webhook link of the channel where the notifications should appear.\n\nIn Discord: Edit Channel > Integrations > Webhooks > New Webhook > Copy Webhook URL.'))}</p>
     <input id="dUrl" placeholder="https://discord.com/api/webhooks/...">`,
    [
      ...(on ? [{ texto: T('Desligar os avisos', 'Turn notifications off'), valor: 'off', esquerda: true }] : []),
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Salvar', 'Save'), valor: 'save', classe: 'verde', antes: () => { S._url = $('dUrl').value.trim(); } },
    ]);
  if (!r) return;
  let url = r === 'off' ? 'off' : S._url;
  if (r === 'off' && !(await perguntar(T('Desligar os avisos no Discord para o grupo todo?', 'Turn off Discord notifications for the whole group?')))) return;
  if (!url) return;
  if (url !== 'off' && /[\s"]/.test(url)) { avisar(T('Esse link tem espaços ou aspas. Copie de novo a URL do webhook.', 'That link has spaces or quotes. Copy the webhook URL again.')); return; }
  maint(T('Configurando os avisos do Discord...', 'Setting up Discord notifications...'), T('Testando o link e gravando a configuração para o grupo todo.', 'Testing the link and saving the settings for the whole group.'), ['-SetWebhook', url]);
}

// ---- túnel

async function tunnelDialog() {
  const on = S.status && S.status.tunel;
  const r = await dialogo(
    `<h2>${T('Conexão por túnel', 'Tunnel connection')}</h2>
     <p class="dica grande">${esc(T('Com o túnel do playit.gg, quem hosteia abre um endereço público e os amigos entram por ele sem instalar o Radmin nem nada. Vale para o grupo todo.',
                                   "With the playit.gg tunnel, whoever hosts opens a public address and friends join through it without installing Radmin or anything else. It applies to the whole group."))}</p>
     <label>${T('Chave secreta do agente', 'Agent secret key')}</label>
     <p class="dica">${esc(T('No site do playit.gg, ao criar um agente do tipo Docker: é o valor que aparece depois de SECRET_KEY=. Ela fica guardada no repositório privado do grupo.',
                             "On the playit.gg website, when creating a Docker-type agent: it's the value shown after SECRET_KEY=. It is kept in the group's private repository."))}</p>
     ${on ? `<p class="dica" style="color:var(--verde-claro)">${T('Já existe uma chave gravada. Deixe em branco para mantê-la.', 'A key is already saved. Leave it empty to keep it.')}</p>` : ''}
     <input id="tKey" type="password" autocomplete="off">
     <label>${T('Endereço público do túnel', 'Public tunnel address')}</label>
     <p class="dica">${esc(T('O endereço que o playit mostra para o túnel de Minecraft Java, como nome.gl.joinmc.link. Se ainda não criou o túnel, deixe em branco: salve a chave, hosteie uma vez para o playit reconhecer o agente, crie o túnel no site e volte aqui.',
                             "The address playit shows for the Minecraft Java tunnel, like name.gl.joinmc.link. If you haven't created the tunnel yet, leave it empty: save the key, host once so playit recognizes the agent, create the tunnel on the website and come back here."))}</p>
     <input id="tAddr" value="${esc(on ? S.status.tunelEndereco || '' : '')}">
     <p class="alerta">${esc(T('Com o túnel, o servidor fica alcançável pela internet. Mantenha ligada a opção "Só entra quem está na whitelist".',
                              'With the tunnel, the server is reachable from the internet. Keep the "Only whitelisted players can join" option on.'))}</p>`,
    [
      ...(on ? [{ texto: T('Desligar o túnel', 'Turn off the tunnel'), valor: 'off', esquerda: true }] : []),
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Salvar', 'Save'), valor: 'save', classe: 'verde', antes: () => { S._key = $('tKey').value.trim(); S._addr = $('tAddr').value.trim().replace(/^\w+:\/\//, ''); } },
    ]);
  if (!r) return;
  let key = '', addr = '';
  if (r === 'save') {
    key = S._key; addr = S._addr; S._key = '';
    if (!key && on) key = 'manter';
    else if (!/^[0-9a-fA-F]{32,}$/.test(key)) { avisar(T('Cole a chave secreta do agente: uma sequência longa de números e letras de a até f.', 'Paste the agent secret key: a long sequence of numbers and the letters a to f.')); return; }
    if (addr && !/^[A-Za-z0-9.-]+\.[A-Za-z]{2,}(:\d{1,5})?$/.test(addr)) { avisar(T('O endereço do túnel deve ser como nome.gl.joinmc.link (com :porta no fim, se o playit mostrar uma).', 'The tunnel address should look like name.gl.joinmc.link (with :port at the end, if playit shows one).')); return; }
  } else if (!(await perguntar(T('Desligar o túnel? O grupo volta a se conectar pelo Radmin.', 'Turn off the tunnel? The group goes back to connecting through Radmin.')))) return;
  if (await maint(T('Configurando a conexão por túnel...', 'Setting up the tunnel connection...'), T('Gravando a configuração para o grupo todo.', 'Saving the settings for the whole group.'), ['-SetTunnel'])) {
    // a chave vai pela entrada do processo, nunca pela linha de comando
    await send(key);
    await send(addr);
  }
}

// ---- conexão direta

async function directDialog() {
  if (S.status.direta) {
    if (await perguntar(T('A conexão direta está ligada para o grupo. Desligar?', 'The direct connection is on for the group. Turn it off?')))
      maint(T('Configurando a conexão direta...', 'Setting up the direct connection...'), T('Gravando a configuração para o grupo todo.', 'Saving the settings for the whole group.'), ['-SetDirect', 'off']);
    return;
  }
  const text = T('Com a conexão direta, quem hosteia pede ao próprio roteador para abrir a porta do servidor, e os amigos conectam direto, sem Radmin e com o menor ping possível.\n\nSó funciona em parte das redes: o roteador precisa aceitar isso (UPnP) e a operadora não pode compartilhar o IP (CGNAT). Quando não dá, o programa avisa e segue pelo túnel ou pelo Radmin. Se o túnel estiver configurado, ele continua no ar como endereço reserva.\n\nAtenção: o endereço divulgado passa a ser o IP público da casa de quem está hosteando, e o servidor fica alcançável pela internet. Mantenha a whitelist ligada.\n\nLigar a conexão direta para o grupo?',
                 "With the direct connection, whoever hosts asks their own router to open the server port, and friends connect directly, without Radmin and with the lowest possible ping.\n\nIt only works on some networks: the router has to allow it (UPnP) and the ISP can't share the IP (CGNAT). When it doesn't work, the program says so and continues through the tunnel or Radmin. If the tunnel is set up, it stays on as a backup address.\n\nNote: the shared address becomes the public IP of the host's home, and the server is reachable from the internet. Keep the whitelist on.\n\nTurn on the direct connection for the group?");
  if (await perguntar(text))
    maint(T('Configurando a conexão direta...', 'Setting up the direct connection...'), T('Gravando a configuração para o grupo todo.', 'Saving the settings for the whole group.'), ['-SetDirect', 'on']);
}

// ---- atualizar o programa

async function updateDialog() {
  const v = S.status.versaoNova;
  if (busy()) return;
  if (await perguntar(T(`Baixar e instalar a versão ${v} do programa neste PC?\n\nO programa fecha para o instalador poder atualizá-lo. O mundo e a configuração do grupo não mudam. Cada pessoa do grupo atualiza no próprio PC.`,
                        `Download and install version ${v} of the program on this PC?\n\nThe program closes so the installer can update it. The world and the group settings don't change. Each person in the group updates on their own PC.`))) {
    S.exitAfter = true;
    maint(T('Atualizando o programa...', 'Updating the program...'), T('Baixando o instalador da versão nova.', 'Downloading the installer for the new version.'), ['-UpdateProgram']);
  }
}

// ---- lista clicavel usada por varios dialogos

function lista(el, itens, aoEscolher, vazio) {
  el.innerHTML = '';
  if (!itens.length) { el.innerHTML = `<div class="vazio">${esc(vazio)}</div>`; return; }
  itens.forEach((texto, i) => {
    const d = document.createElement('div');
    d.textContent = texto;
    d.onclick = () => { el.querySelectorAll('div').forEach((x) => x.classList.toggle('escolhido', x === d)); aoEscolher(i); };
    el.appendChild(d);
  });
}

// ---- plugins / mods do servidor

async function addonsDialog() {
  const st = S.status;
  const modded = st.tipoServidor && st.tipoServidor !== 'paper';
  const pasta = modded ? 'mods' : 'plugins';
  const existing = (await invoke('arquivos_servidor', { pasta })).map((f) => f.nome);
  const add = [], remove = [];
  let chosen = -1;
  const visible = () => [
    ...existing.filter((n) => !remove.includes(n)).map((n) => ({ n, novo: false })),
    ...add.map((p) => ({ n: p.split(/[\\/]/).pop(), novo: true, p })),
  ];
  const redraw = (box) => {
    chosen = -1;
    const items = visible();
    lista(box.querySelector('.lista'), items.map((x) => x.novo ? `${x.n}    ${T('(novo)', '(new)')}` : x.n), (i) => { chosen = i; }, T('Nenhum arquivo ainda.', 'No files yet.'));
  };
  const hint = modded
    ? T(`Arquivos .jar de mods para ${typeName(st.tipoServidor)}, na mesma versão do Minecraft do servidor. Quem joga precisa dos mesmos mods no próprio Minecraft (Opções > Mods para jogar neste PC).`,
        `.jar mod files for ${typeName(st.tipoServidor)}, for the same Minecraft version as the server. Players need the same mods in their own Minecraft (Options > Mods to play on this PC).`)
    : T('Arquivos .jar de plugins para Paper/Spigot/Bukkit. Eles rodam só no servidor: quem joga não precisa instalar nada.', ".jar plugin files for Paper/Spigot/Bukkit. They run only on the server: players don't need to install anything.");
  const r = await dialogo(
    `<h2>${modded ? T('Mods do servidor', 'Server mods') : T('Plugins do servidor', 'Server plugins')}</h2><p class="dica">${esc(hint)}</p><div class="lista"></div>`,
    [
      { texto: T('Adicionar arquivos...', 'Add files...'), esquerda: true, antes: () => {
          invoke('escolher_arquivos', { nome: T('Arquivos .jar', 'JAR files'), extensoes: ['jar'], varios: true }).then((files) => {
            for (const f of files) {
              const name = f.split(/[\\/]/).pop();
              const i = add.findIndex((p) => p.split(/[\\/]/).pop() === name);
              if (i >= 0) add.splice(i, 1);
              add.push(f);
            }
            redraw(caixa);
          });
          return false;
        } },
      { texto: T('Remover selecionado', 'Remove selected'), esquerda: true, antes: () => {
          const item = visible()[chosen];
          if (item) { if (item.novo) add.splice(add.indexOf(item.p), 1); else remove.push(item.n); redraw(caixa); }
          return false;
        } },
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Salvar e enviar', 'Save and upload'), valor: true, classe: 'verde' },
    ],
    (box) => { box.querySelectorAll('.rodape .esquerda')[0].classList.remove('esquerda'); redraw(box); });
  if (!r || (!add.length && !remove.length)) return;
  try {
    await invoke('aplicar_arquivos', { pasta, adicionar: add, remover: remove });
  } catch (e) { avisar(String(e)); return; }
  const message = modded ? 'Mods do servidor atualizados' : 'Plugins do servidor atualizados';
  const word = modded ? 'mods' : 'plugins';
  maint(T(`Enviando os ${word}...`, `Uploading the ${word}...`), T('Gravando a mudança para o grupo todo.', 'Saving the change for the whole group.'), ['-SaveChanges', message]);
}

// ---- modpack

async function pickPack() {
  const files = await invoke('escolher_arquivos', { nome: 'Modpacks', extensoes: ['zip', 'mrpack'], varios: false });
  if (!files.length || /["|]/.test(files[0])) return;
  S.packPath = files[0]; S.pack = null;
  quiet('inspect', 'pack', ['-InspectPack', S.packPath]);
}

async function packDialog() {
  const pack = S.pack;
  if (pack.formato === 'cliente-curseforge') return avisar(T('Esse é o pacote do CurseForge para o jogo: ele só tem a lista dos mods, não os mods.\n\nNa página do modpack, na aba Files, baixe o arquivo marcado como Server Pack e importe esse.', 'That is the CurseForge pack for the game: it only has the list of mods, not the mods themselves.\n\nOn the modpack page, in the Files tab, download the file marked as Server Pack and import that one.'));
  if (pack.formato === 'desconhecido') return avisar(T('Não achei mods dentro desse arquivo. Ele precisa ser um Server Pack (.zip com a pasta mods) ou um .mrpack do Modrinth.', "Couldn't find mods inside that file. It needs to be a Server Pack (.zip with a mods folder) or a Modrinth .mrpack."));
  if (pack.tipo === 'quilt') return avisar(T('Esse modpack é para Quilt, que o programa ainda não suporta.', "That modpack is for Quilt, which the program doesn't support yet."));
  const paperNow = !S.status.tipoServidor || S.status.tipoServidor === 'paper';
  const kind = pack.formato === 'mrpack' ? T('Pacote do Modrinth (.mrpack)', 'Modrinth pack (.mrpack)') : 'Server Pack (.zip)';
  const types = ['fabric', 'neoforge', 'forge'];
  const r = await dialogo(
    `<h2>${esc(pack.nome)}</h2>
     <p class="dica grande">${esc(T(`${kind} com ${pack.mods} mods. Os mods que estão hoje no servidor serão trocados pelos do modpack. Quem joga precisa instalar o mesmo modpack no próprio Minecraft (pelo aplicativo do CurseForge ou do Modrinth).`,
                                   `${kind} with ${pack.mods} mods. The mods currently on the server will be replaced by the modpack's. Players need to install the same modpack in their own Minecraft (through the CurseForge or Modrinth app).`))}</p>
     <p class="dica">${T('Confira o que o programa deduziu do arquivo. Os valores certos estão na página do modpack.', 'Check what the program worked out from the file. The right values are on the modpack page.')}</p>
     <div class="campos">
       <span>${T('Carregador de mods', 'Mod loader')}</span>
       <select id="pTipo">${types.map((t) => `<option value="${t}" ${t === pack.tipo ? 'selected' : ''}>${typeName(t)}</option>`).join('')}</select>
       <span>${T('Versão do Minecraft', 'Minecraft version')}</span><input id="pMc" value="${esc(pack.mc || '')}">
       <span>${T('Versão do carregador', 'Loader version')}</span><input id="pLoader" value="${esc(pack.loader || '')}" title="${T('Em branco usa a versão mais recente para esse Minecraft', 'Empty uses the latest version for that Minecraft')}">
     </div>
     <label class="opcao"><input type="checkbox" id="pMundo" checked ${paperNow ? 'disabled' : ''}> ${T('Começar um mundo novo', 'Start a new world')}</label>
     <p class="alerta">${esc(paperNow
       ? T('O servidor atual é Paper, que guarda o mundo de outro jeito: o modpack começa um mundo novo. O mundo atual continua guardado nos saves.', 'The current server is Paper, which stores the world differently: the modpack starts a new world. The current world is still kept in the saves.')
       : T('Recomendado ao trocar de modpack: um mundo criado com outros mods costuma quebrar. Desmarque só se o modpack for uma atualização do que já está no servidor. O mundo atual continua guardado nos saves.', "Recommended when changing modpacks: a world created with other mods usually breaks. Uncheck only if the modpack is an update of the one already on the server. The current world is still kept in the saves."))}</p>`,
    [
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Importar', 'Import'), valor: true, classe: 'verde', antes: () => { S._p = { t: $('pTipo').value, mc: $('pMc').value.trim(), l: $('pLoader').value.trim(), w: $('pMundo').checked }; } },
    ]);
  if (!r) return;
  const p = S._p;
  if (!/^\d+(\.\d+){1,2}$/.test(p.mc)) return avisar(T("Preencha a versão do Minecraft do modpack, por exemplo 1.20.1 ou 26.3.", "Fill in the modpack's Minecraft version, for example 1.20.1 or 26.3."));
  if (p.l && !/^[\w.+-]+$/.test(p.l)) return avisar(T('A versão do carregador tem caracteres inválidos.', 'The loader version has invalid characters.'));
  let arg = `${S.packPath}|${p.t}|${p.mc}|${p.l}`;
  if (p.w) arg += '|mundo-novo';
  maint(T('Importando o modpack...', 'Importing the modpack...'), T(`Copiando os arquivos de ${pack.nome} e enviando para o grupo. Pode levar alguns minutos.`, `Copying the files of ${pack.nome} and uploading them for the group. It may take a few minutes.`), ['-ImportPack', arg]);
}

// ---- tipo de servidor e versão

async function serverDialog() {
  const info = S.versions;
  const versions = info.versoes || [];
  let chosen = versions.findIndex((v) => v.id === info.atual);
  const radios = [
    ['paper', T('Paper: aceita plugins. Quem joga usa o Minecraft normal, sem instalar nada.', 'Paper: supports plugins. Players use regular Minecraft, without installing anything.')],
    ['fabric', T('Fabric: aceita mods. Todos precisam do Fabric e dos mesmos mods no jogo.', 'Fabric: supports mods. Everyone needs Fabric and the same mods in the game.')],
    ['neoforge', T('NeoForge (experimental): aceita mods; o mais usado em modpacks recentes.', 'NeoForge (experimental): supports mods; the most used in recent modpacks.')],
    ['forge', T('Forge (experimental): aceita mods; comum em modpacks de versões antigas.', 'Forge (experimental): supports mods; common in modpacks for older versions.')],
  ];
  const current = info.tipo || 'paper';
  const r = await dialogo(
    `<h2>${T('Tipo de servidor e versão do Minecraft', 'Server type and Minecraft version')}</h2>
     ${radios.map(([v, t]) => `<label class="opcao"><input type="radio" name="tipo" value="${v}" ${v === current ? 'checked' : ''}> ${esc(t)}</label>`).join('')}
     <label>${T('Versão do Minecraft', 'Minecraft version')}</label>
     <div class="lista"></div>
     <p class="alerta">${esc(T('Todos do grupo precisam jogar na mesma versão. Voltar para uma versão mais antiga pode estragar partes do mundo. Trocar entre Paper e um servidor com mods começa um MUNDO NOVO, porque um não abre o mundo do outro; o mundo atual continua guardado nos saves.',
                              "Everyone in the group needs to play on the same version. Going back to an older version can break parts of the world. Switching between Paper and a modded server starts a NEW WORLD, because one can't open the other's world; the current world is still kept in the saves."))}</p>`,
    [
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Salvar', 'Save'), valor: true, classe: 'verde', antes: () => { S._t = caixa.querySelector('input[name=tipo]:checked').value; } },
    ],
    (box) => {
      const el = box.querySelector('.lista');
      lista(el, versions.map((v) => `${String(v.id).padEnd(10)}Java ${v.java}${v.id === info.atual ? T('    (atual)', '    (current)') : ''}`), (i) => { chosen = i; }, '');
      if (chosen >= 0) { el.children[chosen].classList.add('escolhido'); el.children[chosen].scrollIntoView({ block: 'center' }); }
    });
  if (!r || chosen < 0) return;
  const type = S._t, version = String(versions[chosen].id);
  if (type === current && version === info.atual) return;
  const tn = typeName(type);
  let q = T(`Mudar o servidor do grupo para ${tn}, Minecraft ${version}?\n\nTodo mundo vai precisar jogar nessa versão.`, `Change the group's server to ${tn}, Minecraft ${version}?\n\nEveryone will need to play on this version.`);
  let arg = `${type}|${version}`;
  if ((type === 'paper') !== (current === 'paper')) {
    q += T('\n\nATENÇÃO: trocar entre Paper e um servidor com mods começa um MUNDO NOVO. O mundo atual sai do servidor, mas continua guardado nos saves: para tê-lo de volta, volte para o tipo anterior e use Restaurar um save anterior.',
           '\n\nWARNING: switching between Paper and a modded server starts a NEW WORLD. The current world leaves the server but is still kept in the saves: to get it back, switch back to the previous type and use Restore a previous save.');
    arg += '|mundo-novo';
  }
  if (await perguntar(q)) maint(T('Configurando o servidor...', 'Setting up the server...'), T(`Mudando para ${tn}, Minecraft ${version}.`, `Switching to ${tn}, Minecraft ${version}.`), ['-SetServer', arg]);
}

// ---- ajustes deste PC

async function localDialog() {
  const st = S.status;
  const total = await invoke('memoria_total_gb');
  const saved = (await invoke('ajustes_locais')) || {};
  const mem = [['', T(`Padrão do grupo (${st.memoriaGrupo})`, `Group default (${st.memoriaGrupo})`)]];
  for (const gb of [2, 3, 4, 6, 8, 10, 12, 16]) if (!(total > 0 && gb > total - 2)) mem.push([`${gb}G`, `${gb} GB`]);
  const close = [[0, T('Nunca (eu mesmo fecho)', "Never (I'll close it myself)")], ...[10, 20, 30, 60, 120].map((m) => [m, T(`Depois de ${m} minutos vazio`, `After ${m} minutes empty`)])];
  const langs = [['', T('Automático (idioma do Windows)', 'Automatic (Windows language)')], ['pt', 'Português'], ['en', 'English']];
  const opts = (list, cur) => list.map(([v, t]) => `<option value="${v}" ${String(v) === String(cur ?? '') ? 'selected' : ''}>${esc(t)}</option>`).join('');
  const r = await dialogo(
    `<h2>${T('Ajustes deste PC', 'Settings for this PC')}</h2>
     <label>${T('Memória do servidor', 'Server memory')}</label>
     <p class="dica">${esc((total > 0 ? T(`Este PC tem ${total} GB de memória. `, `This PC has ${total} GB of memory. `) : '') +
       T('Quanto dela o servidor de Minecraft pode usar quando você hosteia. Deixe pelo menos uns 4 GB livres para o Windows e para o seu próprio jogo. Os ajustes desta janela valem só para este PC.',
         'How much of it the Minecraft server can use when you host. Leave at least about 4 GB free for Windows and for your own game. The settings in this window apply only to this PC.'))}</p>
     <select id="aMem">${opts(mem, saved.memoria || '')}</select>
     <label>${T('Fechar sozinho quando esvaziar', 'Close by itself when empty')}</label>
     <p class="dica">${esc(T('Se ninguém estiver online por esse tempo, o servidor salva o mundo, fecha e libera a vez para outra pessoa hostear. Enquanto o servidor está aberto, o programa já impede o PC de suspender por inatividade.',
                            "If nobody is online for that long, the server saves the world, closes and frees the turn for someone else to host. While the server is open, the program already keeps the PC from sleeping due to inactivity."))}</p>
     <select id="aFechar">${opts(close, saved.fecharVazioMinutos || 0)}</select>
     <label>${T('Idioma do programa', 'Program language')}</label>
     <select id="aIdioma">${opts(langs, saved.idioma || '')}</select>`,
    [
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Salvar', 'Save'), valor: true, classe: 'verde', antes: () => { S._a = { m: $('aMem').value, f: Number($('aFechar').value), i: $('aIdioma').value }; } },
    ]);
  if (!r) return;
  const a = S._a, out = {};
  if (a.m) out.memoria = a.m;
  if (a.f > 0) out.fecharVazioMinutos = a.f;
  if (a.i) out.idioma = a.i;
  try { await invoke('salvar_ajustes', { ajustes: out }); } catch (e) { return avisar(String(e)); }
  start('status', ['-Status']);
  if ((a.i || '') !== (saved.idioma || '')) {
    LANG = await invoke('idioma');
    textosFixos();
    render();
  }
}

// ---- mods para jogar neste PC

async function clientModsDialog() {
  const st = S.status;
  const ln = typeName(st.tipoServidor);
  const lv = st.versaoLoader ? ` ${st.versaoLoader}` : '';
  const site = { neoforge: 'https://neoforged.net/', forge: 'https://files.minecraftforge.net/' }[st.tipoServidor] || 'https://fabricmc.net/use/installer/';
  const r = await dialogo(
    `<h2>${T('Mods para jogar neste PC', 'Mods to play on this PC')}</h2>
     <p>${esc(T(`O servidor do grupo usa mods (${ln}${lv}, Minecraft ${st.versaoMinecraft}). Para entrar, o seu Minecraft precisa do ${ln} e dos mesmos mods. Se o grupo usa um modpack do CurseForge ou do Modrinth, o jeito mais fácil é instalar o mesmo modpack pelo aplicativo deles e pular os passos abaixo.`,
                `The group's server uses mods (${ln}${lv}, Minecraft ${st.versaoMinecraft}). To join, your Minecraft needs ${ln} and the same mods. If the group uses a CurseForge or Modrinth modpack, the easiest way is to install the same modpack through their app and skip the steps below.`))}</p>
     <label>${T(`1. Instale o ${ln} no seu Minecraft`, `1. Install ${ln} in your Minecraft`)}</label>
     <p class="dica">${esc(T(`No site, baixe o instalador para Windows, abra-o e escolha a versão ${st.versaoMinecraft} do Minecraft (cliente)${lv ? `, ${ln}${lv}` : ''}. Ele cria um perfil no launcher oficial; é com esse perfil que você joga.`,
                             `On the website, download the Windows installer, open it and choose Minecraft version ${st.versaoMinecraft} (client)${lv ? `, ${ln}${lv}` : ''}. It creates a profile in the official launcher; that is the profile you play with.`))}</p>
     <div><button class="botao" id="cSite">${T(`Abrir o site do ${ln}`, `Open the ${ln} website`)}</button></div>
     <label>${T('2. Copie os mods do grupo', '2. Copy the group mods')}</label>
     <p class="dica">${esc(T('Copia os mods do servidor para a pasta de mods do seu Minecraft. Repita sempre que o grupo mudar os mods. Mods que você colocou por conta própria não são apagados.',
                             "Copies the server's mods to your Minecraft mods folder. Repeat whenever the group changes the mods. Mods you added yourself aren't deleted."))}</p>
     <div class="acoes"><button class="botao verde" id="cCopiar">${T('Copiar os mods do grupo', 'Copy the group mods')}</button><button class="botao" id="cPasta">${T('Abrir a pasta dos mods do grupo', 'Open the group mods folder')}</button></div>`,
    [{ texto: T('Fechar', 'Close'), valor: null }],
    (box) => {
      box.querySelector('#cSite').onclick = () => invoke('abrir', { alvo: site });
      box.querySelector('#cPasta').onclick = () => invoke('abrir', { alvo: 'mods' });
      box.querySelector('#cCopiar').onclick = () => { fundo.hidden = true; S._copiar = true; box.querySelector('.rodape button').click(); };
    });
  if (!S._copiar) return;
  S._copiar = false;
  // antes de copiar, traz os mods mais recentes do GitHub para este PC
  quiet('sync', 'copymods', ['-SyncOnly']);
}

async function copyMods() {
  let r;
  try { r = await invoke('copiar_mods'); } catch (e) { return avisar(String(e)); }
  if (r.estado === 'sem-mods') return avisar(T('O grupo ainda não tem nenhum mod no servidor.', "The group doesn't have any mods on the server yet."));
  if (r.estado === 'sem-jogo') {
    await avisar(T('Não achei o Minecraft na pasta padrão (%APPDATA%\\.minecraft).\n\nSe você usa outro launcher, copie os mods à mão: vou abrir a pasta onde eles estão.',
                   "Couldn't find Minecraft in the default folder (%APPDATA%\\.minecraft).\n\nIf you use another launcher, copy the mods by hand: I'll open the folder where they are."));
    return invoke('abrir', { alvo: 'mods' });
  }
  let text = T(`${r.copiados} mods do grupo copiados para:\n${r.destino}`, `${r.copiados} group mods copied to:\n${r.destino}`);
  if (r.outros > 0) text += T(`\n\nEssa pasta também tem ${r.outros} mods que não são do grupo. Não mexi neles, mas se o jogo não abrir ou não conectar, tire-os de lá.`,
                              `\n\nThat folder also has ${r.outros} mods that aren't from the group. I didn't touch them, but if the game doesn't start or can't connect, take them out of there.`);
  avisar(text);
}

// ---- saves

function formatSave(save) {
  let t = String(save.texto).replace(/\s*\(\d{4}-\d\d-\d\d \d\d:\d\d\)$/, '').replace(/^Backup automatico \((.+?), \d\d:\d\d\)$/, 'Backup automático ($1)');
  if (LANG === 'en') {
    t = t.replace(/^Backup automático \((.+)\)$/, 'Automatic backup ($1)')
         .replace(/^Mundo salvo por (.+)$/, 'World saved by $1')
         .replace(/^Mundo restaurado para o save de (.+) \(por (.+)\)$/, 'World restored to the save from $1 (by $2)')
         .replace(/^Histórico compactado: começa em (.+)$/, 'History compacted: starts at $1');
  }
  return `${save.quando}    ${t}`;
}

async function restoreDialog() {
  const saves = S.saves.saves || [];
  if (!saves.length) return avisar(T('Ainda não há nenhum save guardado.', 'There are no saves kept yet.'));
  let chosen = -1;
  const r = await dialogo(
    `<h2>${T('Restaurar um save anterior', 'Restore a previous save')}</h2>
     <p class="dica">${T('Escolha para qual save o mundo deve voltar. O mundo de agora não é apagado: ele continua nesta lista e dá para voltar a ele depois.',
                         "Choose which save the world should go back to. The current world isn't deleted: it stays in this list and you can go back to it later.")}</p>
     <div class="lista"></div>`,
    [
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Restaurar este save', 'Restore this save'), valor: true, classe: 'verde', id: 'rOk' },
    ],
    (box) => {
      const ok = box.querySelector('#rOk');
      ok.disabled = true;
      const items = saves.map(formatSave);
      items[0] += T('    (mundo atual)', '    (current world)');
      lista(box.querySelector('.lista'), items, (i) => { chosen = i; ok.disabled = i <= 0; }, '');
    });
  if (!r || chosen <= 0) return;
  const save = saves[chosen];
  if (await perguntar(T(`Voltar o mundo para o save de ${save.quando}?\n\nTudo que foi jogado depois disso sai do mundo (mas continua guardado na lista de saves).`,
                        `Restore the world to the save from ${save.quando}?\n\nEverything played after that leaves the world (but is still kept in the list of saves).`)))
    maint(T('Restaurando o mundo...', 'Restoring the world...'), T(`Voltando para o save de ${save.quando} e enviando para o GitHub.`, `Going back to the save from ${save.quando} and uploading to GitHub.`), ['-Restore', String(save.id)]);
}

async function pruneDialog() {
  const total = Number(S.saves.total);
  const r = await dialogo(
    `<h2>${T('Compactar o histórico de saves', 'Compact the save history')}</h2>
     <p>${esc(T(`O histórico tem ${total} saves guardados (a pasta do histórico ocupa ${S.saves.mb} MB neste PC).\n\nQuantos dos saves mais recentes você quer manter?\n\nOs mais antigos são apagados de vez e não poderão mais ser restaurados. O mundo atual não muda.`,
                `The history has ${total} saves kept (the history folder takes ${S.saves.mb} MB on this PC).\n\nHow many of the most recent saves do you want to keep?\n\nThe oldest ones are deleted for good and can no longer be restored. The current world doesn't change.`))}</p>
     <input id="pKeep" value="30" inputmode="numeric">`,
    [
      { texto: T('Cancelar', 'Cancel'), valor: null },
      { texto: T('Compactar', 'Compact'), valor: true, classe: 'verde', antes: () => { S._k = $('pKeep').value.trim(); } },
    ]);
  if (!r) return;
  const keep = Number(S._k);
  if (!Number.isInteger(keep) || keep < 5) return avisar(T('Digite um número a partir de 5.', 'Type a number of 5 or more.'));
  if (total <= keep) return avisar(T(`O histórico só tem ${total} saves. Não há nada para compactar ainda.`, `The history only has ${total} saves. There's nothing to compact yet.`));
  if (await perguntar(T(`Apagar de vez os ${total - keep} saves mais antigos e manter os ${keep} mais recentes?\n\nIsso não pode ser desfeito.`,
                        `Delete the ${total - keep} oldest saves for good and keep the ${keep} most recent ones?\n\nThis can't be undone.`)))
    maint(T('Compactando o histórico...', 'Compacting the history...'), T('Reescrevendo o histórico e enviando para o GitHub. Pode levar alguns minutos em mundos grandes.', 'Rewriting the history and uploading it to GitHub. It may take a few minutes for large worlds.'), ['-Prune', String(keep)]);
}

// ---------------------------------------------------------------- fechar a janela

listen('fechar', async () => {
  if (!busy() || QUIET.includes(S.kind)) { invoke('sair'); return; }
  if (S.closeWhenDone) return;   // ja esta fechando, so falta salvar
  const up = S.kind === 'host' && (S.phase === 'running' || S.phase === 'ready');
  if (up && !S.stopping) {
    if (await perguntar(T('O servidor está aberto.\n\nParar o servidor, salvar o mundo no GitHub e fechar?', 'The server is open.\n\nStop the server, save the world to GitHub and close?'))) {
      S.closeWhenDone = true;
      act('stop');
    }
  } else {
    avisar(T('Ainda estou sincronizando com o GitHub. Espere terminar para fechar.', "I'm still syncing with GitHub. Wait for it to finish before closing."));
  }
});

// ---------------------------------------------------------------- primeira vez neste PC

async function setupScreen() {
  $('principal').hidden = true;
  $('configuracao').hidden = false;
  const sug = await invoke('sugestoes');
  $('cfgTitulo').textContent = T('Bem-vindo ao Minecraft Compartilhado', 'Welcome to Minecraft Compartilhado');
  $('cfgIntro').textContent = T('Configure uma vez e pronto: depois disso o programa abre direto.', "Set it up once and you're done: after that the program opens directly.");
  $('cfgRotuloRepo').textContent = T('Link do grupo', 'Group link');
  $('cfgDicaRepo').textContent = T('O endereço do repositório do grupo no GitHub, que quem criou o servidor te passou. Exemplo: https://github.com/fulano/nosso-servidor',
                                   'The address of the group repository on GitHub, given to you by whoever created the server. Example: https://github.com/someone/our-server');
  $('cfgRotuloNick').textContent = T('Seu nick', 'Your nickname');
  $('cfgDicaNick').textContent = T('Aparece para o grupo como quem está hosteando. Pode ser o seu nick do Minecraft.', "Shown to the group as who's hosting. It can be your Minecraft nickname.");
  $('cfgRotuloPasta').textContent = T('Pasta do servidor', 'Server folder');
  $('cfgDicaPasta').textContent = T('Onde o mundo fica guardado neste PC. Evite pastas do OneDrive.', 'Where the world is kept on this PC. Avoid OneDrive folders.');
  $('cfgEntrar').textContent = T('Baixar e entrar', 'Download and enter');
  $('cfgNick').value = sug.nick;
  $('cfgPasta').value = sug.pasta;
  $('cfgRepo').focus();

  const aviso = (text, erro) => { const a = $('cfgAviso'); a.hidden = !text; a.textContent = text || ''; a.className = 'aviso' + (erro ? ' erro' : ''); };
  $('cfgEntrar').onclick = async () => {
    const repo = $('cfgRepo').value.trim(), nick = $('cfgNick').value.trim(), pasta = $('cfgPasta').value.trim();
    if (!/^https:\/\/github\.com\/[\w.-]+\/[\w.-]+?(\.git)?\/?$/i.test(repo)) return aviso(T('O link do grupo deve ser como https://github.com/fulano/nosso-servidor', 'The group link should look like https://github.com/someone/our-server'), true);
    if (!/^[\w. -]{2,32}$/.test(nick)) return aviso(T('Escolha um nick de 2 a 32 letras ou números.', 'Choose a nickname of 2 to 32 letters or numbers.'), true);
    if (!/^[A-Za-z]:\\/.test(pasta)) return aviso(T('A pasta deve ser um caminho completo, como C:\\MinecraftCompartilhado', 'The folder must be a full path, like C:\\MinecraftCompartilhado'), true);
    $('cfgEntrar').disabled = true;
    try {
      if (!(await invoke('git_instalado'))) {
        aviso(T('Instalando o Git, que o programa usa para baixar e enviar o mundo. Aceite a janela do Windows que pode aparecer...', 'Installing Git, which the program uses to download and upload the world. Accept the Windows prompt that may appear...'));
        if (!(await invoke('instalar_git'))) {
          aviso(T('Não consegui instalar o Git sozinho. Instale pelo site git-scm.com e clique de novo em Baixar e entrar.', "Couldn't install Git automatically. Install it from git-scm.com and click Download and enter again."), true);
          invoke('abrir', { alvo: 'https://git-scm.com/download/win' });
          return;
        }
      }
      aviso(T('Baixando o servidor do grupo. Se o GitHub pedir login, entre com a conta que foi convidada para o grupo...', 'Downloading the group server. If GitHub asks you to sign in, use the account that was invited to the group...'));
      await invoke('configurar_grupo', { repo, nick, pasta });
      aviso('');
      $('configuracao').hidden = true;
      mainScreen();
    } catch (e) {
      const err = String(e);
      const msgs = {
        clone: T('Não consegui baixar o repositório. Confira o link e se você já aceitou o convite do grupo no GitHub.', "Couldn't download the repository. Check the link and whether you've accepted the group invitation on GitHub."),
        'pasta-ocupada': T('Essa pasta já tem outros arquivos. Escolha uma pasta vazia ou nova.', 'That folder already has other files. Choose an empty or new folder.'),
        'sem-programa': T('Esse repositório não parece ser de um servidor do Minecraft Compartilhado.', "That repository doesn't look like a Minecraft Compartilhado server."),
        git: T('O Git não foi encontrado.', "Git wasn't found."),
      };
      aviso(err.startsWith('outro-grupo:')
        ? T(`Essa pasta já tem o servidor de outro grupo (${err.slice(12)}). Escolha outra pasta.`, `That folder already has another group's server (${err.slice(12)}). Choose another folder.`)
        : msgs[err] || err, true);
    } finally {
      $('cfgEntrar').disabled = false;
    }
  };
}

// ---------------------------------------------------------------- inicio

function textosFixos() {
  document.documentElement.lang = LANG;
  $('copiar').textContent = T('Copiar endereço', 'Copy address');
  $('atualizar').textContent = T('Atualizar', 'Refresh');
  $('enviar').textContent = T('Enviar comando', 'Send command');
  $('comando').placeholder = T('Comando do servidor (ex.: list, whitelist add Fulano)', 'Server command (e.g. list, whitelist add Someone)');
  $('rotuloNick').textContent = T('Nick do jogador', "Player's nickname");
  $('rotuloWhitelist').textContent = T('Só entra quem está na whitelist', 'Only whitelisted players can join');
  document.querySelectorAll('[data-texto]').forEach((b) => {
    b.textContent = ({ whitelistAdd: T('Pôr na whitelist', 'Whitelist'), whitelistRemove: T('Tirar da whitelist', 'Unwhitelist'),
                       op: T('Dar admin', 'Make admin'), deop: T('Tirar admin', 'Remove admin'), kick: T('Expulsar do servidor', 'Kick from server') })[b.dataset.texto];
  });
  drawPlayers();
}

function mainScreen() {
  $('principal').hidden = false;
  textosFixos();
  render();
  start('status', ['-Status']);
}

$('primario').onclick = () => act(S.primary);
$('secundario').onclick = () => act(S.secondary);
$('atualizar').onclick = () => start('status', ['-Status']);
$('opcoes').onclick = openMenu;
$('enviar').onclick = sendCommand;
$('comando').onkeydown = (e) => { if (e.key === 'Enter') sendCommand(); };
document.querySelectorAll('[data-comando]').forEach((b) => { b.onclick = () => playerCommand(b.dataset.comando); });
$('whitelist').onchange = () => { const c = $('whitelist').checked ? 'whitelist on' : 'whitelist off'; log('> ' + c); send(c); };
$('copiar').onclick = async () => {
  await navigator.clipboard.writeText($('endereco').textContent).catch(() => {});
  $('copiar').textContent = T('Copiado!', 'Copied!');
  setTimeout(() => { $('copiar').textContent = T('Copiar endereço', 'Copy address'); }, 1800);
};

// parado: confere o status sozinho a cada 30 segundos
setInterval(() => {
  if ($('principal').hidden || busy() || !fundo.hidden) { S.idle = 0; return; }
  if (++S.idle >= 30) { S.idle = 0; start('status', ['-Status']); }
}, 1000);

(async () => {
  LANG = await invoke('idioma');
  if (await invoke('pasta_grupo')) mainScreen(); else setupScreen();
})();
