"""Apoio aos testes de cenario.

  apoio.py discord <log> <porta>        Discord falso: grava cada aviso recebido.
  apoio.py packs <pasta>                cria modpacks de teste (Server Pack, .mrpack, invalidos).
"""
import json
import sys
import urllib.request
import zipfile
from http.server import BaseHTTPRequestHandler, HTTPServer


def discord(log, port):
    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
            with open(log, 'a', encoding='utf-8') as f:
                f.write(json.loads(body.decode('utf-8'))['content'] + '\n')
            self.send_response(204)
            self.end_headers()

        def log_message(self, *args):
            pass

    HTTPServer(('127.0.0.1', int(port)), Handler).serve_forever()


def packs(folder):
    # Server Pack no estilo do CurseForge, dentro de uma subpasta
    with zipfile.ZipFile(f'{folder}/ServerPack.zip', 'w') as z:
        root = 'MeuPack-Server-1.2/'
        z.writestr(root + 'mods/mod-a.jar', b'A' * 500)
        z.writestr(root + 'mods/mod-b.jar', b'B' * 500)
        z.writestr(root + 'config/mod-a.toml', 'opcao = true\n')
        z.writestr(root + 'kubejs/server_scripts/a.js', '// script\n')
        z.writestr(root + 'neoforge-21.1.95-installer.jar', b'x')
        z.writestr(root + 'startserver.bat', 'java ...')
        z.writestr(root + 'server.properties', 'server-port=1234\n')
        z.writestr(root + 'libraries/a/b.jar', b'x')
        z.writestr(root + 'variables.txt', 'MINECRAFT_VERSION=1.21.1\nMODLOADER=NeoForge\nMODLOADER_VERSION=21.1.95\n')
    # pacote de cliente do CurseForge (so a lista dos mods): deve ser recusado
    with zipfile.ZipFile(f'{folder}/Cliente.zip', 'w') as z:
        z.writestr('manifest.json', json.dumps({'manifestType': 'minecraftModpack'}))
    # .mrpack com um mod de verdade do Modrinth
    url = 'https://api.modrinth.com/v2/project/fabric-api/version?game_versions=%5B%2226.3%22%5D&loaders=%5B%22fabric%22%5D'
    request = urllib.request.Request(url, headers={'User-Agent': 'mc-compartilhado-testes/1.0'})
    version = json.load(urllib.request.urlopen(request, timeout=30))[0]
    file = [f for f in version['files'] if f['primary']][0]
    index = {
        'formatVersion': 1, 'game': 'minecraft', 'versionId': '1.0', 'name': 'Pack Fabric de Teste',
        'files': [
            {'path': 'mods/' + file['filename'], 'hashes': file['hashes'], 'env': {'client': 'required', 'server': 'required'}, 'downloads': [file['url']], 'fileSize': file['size']},
            {'path': 'mods/so-cliente.jar', 'hashes': {'sha1': '0' * 40}, 'env': {'client': 'required', 'server': 'unsupported'}, 'downloads': ['https://cdn.modrinth.com/nao-existe.jar'], 'fileSize': 1},
        ],
        'dependencies': {'minecraft': '26.3', 'fabric-loader': '0.20.1'},
    }
    with zipfile.ZipFile(f'{folder}/PackFabric.mrpack', 'w') as z:
        z.writestr('modrinth.index.json', json.dumps(index))
        z.writestr('overrides/config/geral.toml', 'geral = 1\n')
        z.writestr('server-overrides/config/servidor.toml', 'servidor = 1\n')
        z.writestr('client-overrides/options.txt', 'x')
    # .mrpack malicioso: caminho que sai da pasta
    bad = dict(index)
    bad['files'] = [{'path': '../../fora.jar', 'hashes': file['hashes'], 'env': {'server': 'required'}, 'downloads': [file['url']]}]
    with zipfile.ZipFile(f'{folder}/Malicioso.mrpack', 'w') as z:
        z.writestr('modrinth.index.json', json.dumps(bad))
    print(file['filename'])


if __name__ == '__main__':
    if sys.argv[1] == 'discord':
        discord(sys.argv[2], sys.argv[3])
    elif sys.argv[1] == 'packs':
        packs(sys.argv[2])
