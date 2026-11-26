# F1: roteiro de teste no macOS e no Windows

Código da F1 que só rodou no Linux (KDE/Wayland, cofre KWallet): cofre de
segredos do sistema, login TIDAL (device code e PKCE), restauração da
sessão ao abrir, logout e conta no topo. O tráfego de rede é o mesmo nos
três sistemas; o que muda é o cofre e o navegador.

**Regra de ouro:** o cofre guarda o grant com o refresh token. Nunca
prints do conteúdo da entrada do cofre, nem do `settings.json` se você
preencher client ids.

## Preparar

- Igual à F0: Rust 1.98.0 (Xcode CLT no macOS; VS 2022 Build Tools + MSVC no
  Windows), e `cargo run -p tidalgpui` na raiz.
- Internet liberada para `auth.tidal.com` e `api.tidal.com`.
- Nada em `settings.json` precisa ser configurado: sem ids customizados o
  app usa os públicos embutidos.

## Linux (fumaça ao vivo, com o autor)

1. Login PKCE: botão "Log in with Max (hi-res)" abre o navegador; entre na
   sua conta TIDAL; o navegador cai em `tidal.com/android/login/auth?code=…`.
   Copie o endereço inteiro, cole no campo, "Continue".
2. Logado: nome e foto no avatar do topo; tooltip com o nome; menu com
   "Log out".
3. Feche o app e reabra: entra direto, sem login (grant do cofre).
4. "Log out": volta à tela de login e o KWallet deixa de ter a entrada
   `tidal-grant` (serviço `tidalgpui`).
5. Login device: "Log in", anote o código, abra o endereço mostrado,
   aprove no navegador — o app entra sozinho.
6. Fonte: conferir se os pesos 500/600/700 da Hanken aparecem distintos
   (título vs. corpo vs. botões). Pendência da F0 — se parecer tudo igual,
   o problema é o text system, não a fonte (arquivo variável 100–900).

## macOS (Keychain)

7. Login PKCE (passo 1 acima). Na primeira gravação o macOS pergunta se o
   "tidalgpui" pode usar a chave: **Allow** (ou Always Allow).
8. Conferir no Keychain Access: entrada `tidal-grant` do app; NÃO abrir o
   conteúdo.
9. Fechar (Cmd+Q) e reabrir: entra sem login. Se o Keychain estiver
   travado, anote o que acontece (esperado: login ou aviso, sem pânico).
10. "Log out": entrada removida do Keychain e volta à tela de login.
11. Negar acesso ao Keychain quando perguntar: o app deve seguir logado na
    sessão com o aviso "vale até fechar o app" — nunca gravar em arquivo.

## Windows (Credential Manager)

12. Login PKCE (passo 1 acima).
13. Painel de Controle → Credential Manager → Credenciais do Windows:
    entrada do app `tidal-grant` (recurso `tidalgpui`). NÃO ver o conteúdo.
14. Fechar e reabrir: entra sem login.
15. "Log out": entrada removida e volta à tela de login.
16. Mesma conferência de fonte do passo 6.

## Registrar para cada sistema

- Login PKCE e device funcionaram (sim/não + o que diveriu).
- Restauração ao reabrir sem novo login (sim/não).
- Logout apagou a entrada do cofre (sim/não).
- Cofre negado/indisponível: app segue com aviso em vez de travar (sim/não).
- Pesos da fonte distintos (sim/não/prints).
- Prints da tela de login em cada estado e do topo com o avatar.

Mande os resultados; o que divergir vira issue com o print anexado.
