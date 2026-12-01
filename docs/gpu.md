# Qual GPU o app usa

O app renderiza pela GPU via wgpu. Em cada início, o toolkit registra no
log quais adaptadores encontrou e qual escolheu — procure no stderr por:

```text
Found 2 GPU adapter(s):
  - NVIDIA GeForce ... (vendor=0x10de, device=0x..., backend=Vulkan, type=DiscreteGpu)
  - Intel ... (vendor=0x8086, device=0x..., backend=Vulkan, type=IntegratedGpu)
Testing adapter: NVIDIA GeForce ... (Vulkan)...
Selected GPU (passed configuration test): NVIDIA GeForce ... (Vulkan)
```

Essas linhas saem com o filtro padrão (o alvo
`gpui_wgpu::wgpu_context` já vem em `info` no `main.rs`). Para ver mais,
rode com `RUST_LOG=info` (ou `debug`).

## Como a escolha é feita

Na ordem: (1) o override `ZED_DEVICE_ID`, (2) a GPU do compositor,
(3) o tipo (discreta antes da integrada, integrada antes das demais),
(4) o backend (Vulkan antes de GL). Encontrada a ordem, cada adaptador
é **testado de verdade** configurando a superfície da janela — o
primeiro que passa vence. Um adaptador pode aparecer na lista e mesmo
assim perder no teste (ver o caso Wayland abaixo); nesse caso o log
mostra `Adapter ... failed: ..., trying next...`.

## A dedicada por padrão

Ajustes › Geral › Avançado tem "Aceleração por GPU dedicada", ligada por
padrão. Ligada, o app define `DRI_PRIME=1` sozinho no Linux antes de
iniciar o GPUI — salvo o `DRI_PRIME` que o usuário já definiu, que nunca
é sobrescrito. Vale no próximo início (o ambiente é lido na criação do
contexto). Desligada, nada é definido e vale a ordem padrão do wgpu
(discreta antes da integrada, com teste de superfície por adaptador).

Se a janela não abrir com a dedicada (o `DRI_PRIME=1` pode esconder a
integrada no Mesa e a superfície da discreta falhar no Wayland híbrido),
o app tenta de novo sem ele — caindo na integrada — e mostra um aviso uma
vez ("GPU dedicada indisponível; usando a GPU padrão.").

A média de quadros da animação sai no log a cada 10 s, sob o alvo
`tidalgpui::perf`:

```text
fps médio 59.8
```

## Forçar a discreta

- `ZED_DEVICE_ID=<hex>`: o id de 4 dígitos hex do campo `device` da
  lista `Found ...` (vale com ou sem `0x`, ex. `ZED_DEVICE_ID=0x6390`).
  Vale no próximo início — defina antes de abrir o app.
- Mesa/GL manual: `DRI_PRIME=1 ./tidalgpui`, ou o atalho `prime-run ./tidalgpui`.
- Escolher o driver Vulkan: `VK_ICD_FILENAMES` com o JSON do ICD da
  discreta (o loader Vulkan respeita; o Mesa também obedece `DRI_PRIME`).

## Por que a discreta pode cair no Wayland híbrido

No híbrido (Intel + NVIDIA) o compositor de Wayland costuma rodar na
integrada. A NVIDIA anuncia suporte a Wayland via Vulkan, mas na hora
de configurar a superfície de verdade o teste falha — porque a
superfície pertence ao compositor da outra GPU. O app então passa para
o próximo adaptador (a integrada) e segue nela. Se o log mostra a
discreta em `Found ...` seguida de `failed: ...` e a integrada como
`Selected GPU`, é esse o caso: force com `ZED_DEVICE_ID` ou suba o app
numa sessão X11/`prime-run` e compare.
