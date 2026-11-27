# Auditoria de licenças — dependências do workspace

Método: todos os 909 pacotes do `Cargo.lock` conferidos por campo `license`
no `Cargo.toml` do registro local; os que declaram `license-files`
(macOS/Windows-only, não extraídos nesta máquina) conferidos via API do
crates.io (endpoint de versão). Auditoria feita em 2026-11-27.

## Resultado

- **Permissivas (~880):** MIT, Apache-2.0, Zlib, BSD-2/3, ISC, Unicode-3.0,
  0BSD, Unlicense — inclusive todo o ecossistema gpui-pre/gpui-fast
  (Apache-2.0) e os crates de plataforma (objc2 MIT, windows MIT OR
  Apache-2.0, mach2 BSD/MIT/Apache, kqueue/ntapi/tokio-socks MIT, etc.).
- **Copyleft fraco (8):** MPL-2.0 — nível de ARQUIVO, compatível com
  distribuição fechada. Obrigação só surge se MODIFICARMOS o código desses
  crates (aí o arquivo modificado é publicado). Destaque: **symphonia**
  (decode de áudio, aviso no `THIRD-PARTY.md`).
- **GPL/AGPL/LGPL estrito: NENHUM.**

Falsos positivos da varredura automática (licenças duplas — usamos o braço
permissivo, sem obrigação copyleft):

- `r-efi` 5.3.0/6.0.0 — `MIT OR Apache-2.0 OR LGPL-2.1-or-later`
- `self_cell` 1.3.0 — `Apache-2.0 OR GPL-2.0-only`

## Obrigações práticas

1. `THIRD-PARTY.md` mantém aviso por componente (symphonia MPL-2.0, rusty_aac,
   alsa, quick-xml, OFL da fonte, ISC dos ícones, MIT do TidalFast).
2. Nunca bifurcar/patchear crate MPL-2.0 sem publicar o arquivo alterado.
3. Reauditar ao adicionar dependência nova (a porta de entrada de copyleft é
   nova dependência, não upgrade das atuais) — e antes da F8 (vídeo/HLS),
   conferir o que entrar.

Auditoria automática (script ad-hoc, não commitado) + conferência manual
via API; resultado arquivado aqui porque a pergunta volta periodicamente.
