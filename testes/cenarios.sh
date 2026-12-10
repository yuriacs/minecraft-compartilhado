#!/usr/bin/env bash
# Testes de cenario do nucleo do Minecraft Compartilhado.
#
# Monta um grupo de teste com dois jogadores (Ana e Bia) sobre um repositorio
# local, um Discord falso, e confere os casos principais: trava, assumir,
# sessao com backup automatico, plugins, saves, compactar, configuracoes,
# modpacks, fechar quando esvaziar e janela que morre com o servidor aberto.
#
# Uso:  testes/cenarios.sh <mcc.exe ou host.ps1> [pasta de trabalho]
#   MC_TESTE_CACHE=<pasta>  pasta com .runtime/java-25 e server/paper-*.jar ja
#                           baixados, para nao baixar de novo (opcional).
#   MC_TESTE_SO=<nomes>     roda so os blocos citados (ex.: "basico saves").
# Os servidores de teste usam a porta 25599.

set -u
IMPL="$1"
WORK="${2:-$(mktemp -d)}"
HERE="$(cd "$(dirname "$0")" && pwd)"
MODELO="$(cd "$HERE/.." && pwd)"
PASS=0
FAIL=0
OUT=""
CODE=0
DISCORD_PORT=8771

case "$IMPL" in
    *.ps1) KIND=ps ;;
    *) KIND=rust; IMPL="$(cd "$(dirname "$IMPL")" && pwd)/$(basename "$IMPL")" ;;
esac

ok() { echo "  ok      $1"; PASS=$((PASS + 1)); }
bad() {
    echo "  FALHOU  $1"
    FAIL=$((FAIL + 1))
    printf '%s\n' "$OUT" | grep -v '^\s*$' | tail -6 | sed 's/^/            | /'
}
check() { local what="$1"; shift; if "$@" > /dev/null 2>&1; then ok "$what"; else bad "$what"; fi; }
has() { printf '%s' "$OUT" | grep -qE "$1"; }
want() { case " ${MC_TESTE_SO:-tudo} " in *" tudo "* | *" $1 "*) echo; echo "## $1"; return 0 ;; *) return 1 ;; esac; }

# roda o nucleo numa pasta de jogador; a entrada vem do que estiver no stdin
run() {
    local folder="$1"; shift
    if [ "$KIND" = ps ]; then
        OUT=$(powershell -NoProfile -ExecutionPolicy Bypass -File "$folder/scripts/host.ps1" "$@" 2>&1)
    else
        OUT=$("$IMPL" --pasta "$folder" "$@" 2>&1)
    fi
    CODE=$?
}

remote_log() { git -C "$WORK/remote.git" log --format=%s main; }
remote_has_lock() { git -C "$WORK/remote.git" cat-file -e main:host.lock.json 2> /dev/null; }
discord_has() { grep -qE "$1" "$WORK/discord.log" 2> /dev/null; }
remote_log_has_backup() { remote_log | grep -q 'Backup automatico (Ana'; }

# ---------------------------------------------------------------- montagem

echo "Pasta de trabalho: $WORK ($KIND)"
rm -rf "$WORK" && mkdir -p "$WORK" || exit 2
git init -q --bare -b main "$WORK/remote.git"
git clone -q "$MODELO" "$WORK/seed" 2> /dev/null
(
    cd "$WORK/seed" || exit 2
    git remote set-url origin "$WORK/remote.git"
    python - "$DISCORD_PORT" << 'EOF'
import io, json, sys
p = 'scripts/config.json'
c = json.load(io.open(p, encoding='utf-8-sig'))
c.update({'memoria': '2G', 'backupMinutos': 0.5, 'idiomaGrupo': 'pt',
          'discordWebhook': 'http://127.0.0.1:%s/api/webhooks/1/teste' % sys.argv[1]})
io.open(p, 'w', encoding='utf-8').write(json.dumps(c, indent=2) + '\n')
EOF
    printf 'server-port=25599\nwhite-list=false\n' > server/server.properties
    printf 'eula=true\n' > server/eula.txt
    printf '0.9.0\n' > scripts/versao.txt
    git add -A && git -c user.name=Teste -c user.email=t@example.invalid commit -q -m "Grupo de teste"
    git push -q origin HEAD:main
)
for who in Ana Bia; do
    folder="$WORK/$who"
    git clone -q "$WORK/remote.git" "$folder"
    git -C "$folder" config user.name "$who"
    git -C "$folder" config user.email "$who@example.invalid"
    mkdir -p "$folder/.runtime"
    printf '{"idioma":"pt"}' > "$folder/.runtime/local.json"
    if [ -n "${MC_TESTE_CACHE:-}" ]; then
        cp -r "$MC_TESTE_CACHE/.runtime/java-"* "$folder/.runtime/" 2> /dev/null
        cp "$MC_TESTE_CACHE"/server/paper-*.jar "$folder/server/" 2> /dev/null
    fi
done
A="$WORK/Ana"
B="$WORK/Bia"
python "$HERE/apoio.py" discord "$WORK/discord.log" "$DISCORD_PORT" &
DISCORD_PID=$!
trap 'kill $DISCORD_PID 2> /dev/null' EXIT
sleep 1

# ---------------------------------------------------------------- basico

if want basico; then
    run "$A" -Status < /dev/null
    check "status sem ninguem hosteando" has 'Ningu..?m est'
    run "$A" -Status -Gui < /dev/null
    check "status para a janela (JSON)" has '@@STATUS@@\{.*"trava":null.*"tipoServidor":"paper"'
    run "$A" -SetWebhook "https://exemplo.com/x" < /dev/null
    check "webhook invalido e recusado" test "$CODE" -eq 1
    run "$A" -SetServer "paper|9.9" < /dev/null
    check "versao inexistente e recusada" test "$CODE" -eq 1
    run "$A" -ListVersions -Gui < /dev/null
    check "lista de versoes (JSON)" has '@@VERSIONS@@\{.*"versoes":\[\{"id"'
    printf '{"idioma":"en"}' > "$A/.runtime/local.json"
    run "$A" -Status < /dev/null
    check "mensagens em ingles" has 'Nobody is hosting'
    printf '{"idioma":"pt"}' > "$A/.runtime/local.json"
    run "$B" -SyncOnly < /dev/null
    check "sincronizar sem hostear" test "$CODE" -eq 0
fi

# ---------------------------------------------------------------- trava e sessao

if want sessao; then
    # Bia pega a trava "na mao" (como se estivesse hosteando) e some
    (
        cd "$B" && printf '{"host":"Bia","desde":"2026-01-01 10:00","endereco":"bia.exemplo:25565","sinalUtc":"2026-01-01 10:00:00"}\n' > host.lock.json
        git add host.lock.json && git commit -q -m "Bia comecou a hostear" && git push -q
    )
    run "$A" < /dev/null
    check "outra pessoa hosteando: nao entra" has 'sendo hosteado'
    check "  e a trava continua com a Bia" remote_has_lock

    run "$A" -Force < <(printf 'n\n')
    check "assumir recusado: sai sem mudar nada" test "$CODE" -eq 1

    # assumir de verdade: sessao com backup automatico (a cada 30 s)
    OUT=$( { echo s; sleep 110; echo stop; } | if [ "$KIND" = ps ]; then
        powershell -NoProfile -ExecutionPolicy Bypass -File "$A/scripts/host.ps1" -Force 2>&1
    else
        "$IMPL" --pasta "$A" -Force 2>&1
    fi )
    printf '%s\n' "$OUT" > "$WORK/sessao.log"
    check "sessao: servidor abriu" has '\]: Done \('
    check "sessao: backup automatico enviado" remote_log_has_backup
    check "sessao: mundo salvo no fim" has 'Mundo salvo e trava liberada'
    check "sessao: trava liberada no GitHub" bash -c "! git -C '$WORK/remote.git' cat-file -e main:host.lock.json"
    check "discord: assumiu" discord_has 'assumiu o servidor que estava com \*\*Bia'
    check "discord: abriu (com endereco)" discord_has 'abriu o servidor de Minecraft'
    check "discord: fechou" discord_has 'fechou o servidor\. Mundo salvo'

    # a Bia volta: a sessao dela foi superada
    run "$B" < <(printf 'n\n')
    check "host antigo volta: pergunta e respeita o nao" test "$CODE" -eq 1
fi

# ---------------------------------------------------------------- plugins, saves e compactar

if want saves; then
    git -C "$B" fetch -q && git -C "$B" reset -q --hard origin/main && git -C "$B" clean -fdq
    git -C "$A" fetch -q && git -C "$A" reset -q --hard origin/main
    mkdir -p "$A/server/plugins" && head -c 3000 /dev/urandom > "$A/server/plugins/Teste.jar"
    run "$A" -SaveChanges "Plugins do servidor atualizados" < /dev/null
    check "plugin enviado ao grupo" bash -c "git -C '$WORK/remote.git' cat-file -e main:server/plugins/Teste.jar"

    # varios saves para listar, restaurar e compactar
    for i in 1 2 3 4 5 6 7; do
        echo "sessao $i" > "$A/server/sessao.txt"
        git -C "$A" add -A && git -C "$A" commit -q -m "Mundo salvo por Ana (2026-01-0$i 10:00)"
    done
    git -C "$A" push -q
    run "$A" -ListSaves -Gui < /dev/null
    check "lista de saves (JSON)" has '@@SAVES@@\{.*"total":'
    oldest=$(git -C "$A" log --format='%H %s' | grep 'Mundo salvo por Ana (2026-01-01' | cut -d' ' -f1)
    run "$A" -Restore "$oldest" < /dev/null
    check "restaurar um save" bash -c "[ \"\$(git -C '$A' rev-parse HEAD:server/sessao.txt)\" = \"\$(git -C '$A' rev-parse $oldest:server/sessao.txt)\" ]"
    check "  e o commit chegou ao GitHub" bash -c "git -C '$WORK/remote.git' log -1 --format=%s main | grep -q 'Mundo restaurado'"

    tree_before=$(git -C "$A" rev-parse HEAD^{tree})
    run "$A" -Prune 5 < /dev/null
    check "compactar o historico" has 'compactado'
    check "  o mundo atual nao mudou" bash -c "[ \"\$(git -C '$A' rev-parse HEAD^{tree})\" = '$tree_before' ]"
    run "$B" -Status < /dev/null
    check "  o outro PC se realinha sozinho" bash -c "[ \"\$(git -C '$B' rev-parse HEAD)\" = \"\$(git -C '$WORK/remote.git' rev-parse main)\" ]"
    run "$A" -Prune 2 < /dev/null
    check "compactar com menos de 5 e recusado" test "$CODE" -eq 1
fi

# ---------------------------------------------------------------- configuracoes

if want config; then
    git -C "$A" fetch -q && git -C "$A" reset -q --hard origin/main
    key=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    run "$A" -SetTunnel -Gui < <(printf '%s
teste.gl.joinmc.link
' "$key")
    check "ligar o tunel" bash -c "grep -q '$key' '$A/scripts/config.json'"
    run "$A" -SetTunnel -Gui < <(printf '\n\n')
    check "desligar o tunel" bash -c "! grep -q '$key' '$A/scripts/config.json'"
    run "$A" -SetDirect on < /dev/null
    check "ligar a conexao direta" bash -c "grep -q '\"conexaoDireta\": *true' '$A/scripts/config.json'"
    run "$A" -SetDirect off < /dev/null
    check "desligar a conexao direta" bash -c "grep -q '\"conexaoDireta\": *false' '$A/scripts/config.json'"
    mkdir -p "$A/server/world" && echo x > "$A/server/world/level.dat"
    run "$A" -SaveChanges "Mundo de teste" < /dev/null
    run "$A" -SetServer "fabric|26.3" < /dev/null
    check "trocar para mods sem mundo novo e recusado" test "$CODE" -eq 1
    run "$A" -SetServer "fabric|26.3|mundo-novo" < /dev/null
    check "trocar para Fabric com mundo novo" bash -c "grep -q '\"tipoServidor\": *\"fabric\"' '$A/scripts/config.json'"
    run "$A" -SetServer "paper|26.3|mundo-novo" < /dev/null
    check "voltar para Paper" bash -c "grep -q '\"tipoServidor\": *\"paper\"' '$A/scripts/config.json'"
    run "$A" -UpdateProgram < /dev/null
    check "atualizar o programa (da versao publicada)" bash -c "[ \"\$(tr -d '\r\n' < '$A/scripts/versao.txt')\" != '0.9.0' ]"
fi

# ---------------------------------------------------------------- modpacks

if want modpacks; then
    git -C "$A" fetch -q && git -C "$A" reset -q --hard origin/main
    mkdir -p "$WORK/packs" && python "$HERE/apoio.py" packs "$WORK/packs" > /dev/null
    packs="$WORK/packs"
    [ "$KIND" = rust ] && packs=$(cygpath -w "$WORK/packs" 2> /dev/null || echo "$WORK/packs")
    run "$A" -InspectPack "$packs/ServerPack.zip" -Gui < /dev/null
    check "examinar Server Pack" has '"tipo":"neoforge".*"mc":"1.21.1".*"loader":"21.1.95"'
    run "$A" -InspectPack "$packs/PackFabric.mrpack" -Gui < /dev/null
    check "examinar .mrpack" has '"formato":"mrpack".*"tipo":"fabric"'
    run "$A" -ImportPack "$packs/Cliente.zip|forge|1.20.1|" < /dev/null
    check "pacote de cliente e recusado" test "$CODE" -eq 1
    run "$A" -ImportPack "$packs/Malicioso.mrpack|fabric|26.3|0.20.1" < /dev/null
    check "modpack malicioso e recusado" test "$CODE" -eq 1
    check "  sem sujar a pasta" bash -c "[ -z \"\$(git -C '$A' status --porcelain)\" ]"
    run "$A" -ImportPack "$packs/ServerPack.zip|neoforge|1.21.1|21.1.95|mundo-novo" < /dev/null
    check "importar Server Pack" bash -c "git -C '$WORK/remote.git' cat-file -e main:server/mods/mod-a.jar && git -C '$WORK/remote.git' cat-file -e main:server/kubejs/server_scripts/a.js"
    check "  sem trazer o que e de cada PC" bash -c "! git -C '$WORK/remote.git' cat-file -e main:server/startserver.bat"
    run "$A" -ImportPack "$packs/PackFabric.mrpack|fabric|26.3|0.20.1" < /dev/null
    check "importar .mrpack (baixa do Modrinth)" bash -c "ls '$A/server/mods/' | grep -q fabric-api && [ ! -f '$A/server/mods/mod-a.jar' ]"
    run "$A" -SetServer "paper|26.3|mundo-novo" < /dev/null
fi

# ---------------------------------------------------------------- sessao interrompida, fechar sozinho, janela morta

if want quedas; then
    git -C "$A" fetch -q && git -C "$A" reset -q --hard origin/main
    # "a luz acabou": trava da Ana enviada e mundo mudado so no PC dela
    (
        cd "$A" && printf '{"host":"Ana","desde":"2026-01-01 10:00","endereco":null,"sinalUtc":"2026-01-01 10:00:00"}\n' > host.lock.json
        git add host.lock.json && git commit -q -m "Ana comecou a hostear" && git push -q
        echo "progresso" > server/depois.txt
    )
    run "$A" -SaveOnly < /dev/null
    check "enviar sessao pendente" bash -c "git -C '$WORK/remote.git' cat-file -e main:server/depois.txt && ! git -C '$WORK/remote.git' cat-file -e main:host.lock.json"

    printf '{"idioma":"pt","fecharVazioMinutos":1}' > "$A/.runtime/local.json"
    OUT=$( { sleep 240; } | if [ "$KIND" = ps ]; then
        powershell -NoProfile -ExecutionPolicy Bypass -File "$A/scripts/host.ps1" 2>&1
    else
        "$IMPL" --pasta "$A" 2>&1
    fi )
    check "fechar sozinho quando vazio" has 'Ningu..?m online h..?.? 1 minutos'
    check "discord: fechou sozinho" discord_has 'fechou sozinho por ficar vazio'
    printf '{"idioma":"pt"}' > "$A/.runtime/local.json"

    # a janela morre com o servidor aberto: o nucleo fecha e salva sozinho
    sleep 600 &
    window=$!
    ( sleep 45; kill $window ) &
    OUT=$( { sleep 200; } | if [ "$KIND" = ps ]; then
        powershell -NoProfile -ExecutionPolicy Bypass -File "$A/scripts/host.ps1" -Gui -ParentPid "$(cat /proc/$window/winpid 2> /dev/null || echo $window)" 2>&1
    else
        "$IMPL" --pasta "$A" -Gui -ParentPid "$(cat /proc/$window/winpid 2> /dev/null || echo $window)" 2>&1
    fi )
    check "janela morta: servidor fecha e salva" has 'Mundo salvo e trava liberada'
fi

echo
echo "Resultado: $PASS ok, $FAIL falharam"
exit "$FAIL"
