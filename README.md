<div align="center">

![Kapemero-Legacy — Vice City Big Update v0.2.0](docs/assets/vice_city_banner.svg)

<br/>

[![CI](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml/badge.svg)](https://github.com/kaperm3ro/Kapemero-legacy/actions/workflows/ci.yml)
![Big Update](https://img.shields.io/badge/BIG%20UPDATE-v0.2.0%20Vice%20City-C9349B?style=flat-square&labelColor=3B146B)
![FPS 3D](https://img.shields.io/badge/3D%20Open%20World-3.8--5.5%20FPS%20Nativo%20%7C%20~8--15%20FG-F36A78?style=flat-square&labelColor=3B146B)
![FrameGen](https://img.shields.io/badge/RX%20580%20FrameGen-2x%20%2F%203x%20(2.0%20ms%20GPU)-FF9B55?style=flat-square&labelColor=3B146B)
![Tests](https://img.shields.io/badge/Tests-500%2B%20Passing%20(31%2F31%20ISA)-FFB456?style=flat-square&labelColor=3B146B)
![License](https://img.shields.io/badge/License-GPL--3.0--or--later-7B208F?style=flat-square&labelColor=3B146B)

**Hardware alvo:** Intel Core i7-2600 (Sandy Bridge 2011 · AVX1) · H61 PCIe 2.0 · AMD Radeon RX 580 2048SP 8 GB (Polaris Wave64) · 16 GB DDR3 · HDD Mecânico + SSD Cache

</div>

---

> [!IMPORTANT]
> **Leia antes de baixar:** o **Kapemero-Legacy** é um projeto open-source de **preservação, compatibilidade e engenharia de estabilidade em hardware legado (2011–2017)**, derivado do ecossistema `VIctory` em Rust + Assembly x86-64. Ele **não** contém arquivos, assets, saves ou binários proprietários do jogo — você precisa fornecer sua própria cópia Xbox Series S (`game_scarlett_master.exe`) e o Microsoft Direct3D 12 Agility SDK (`D3D12Core.dll`).

Mantido por **Kaper (`kaperm3ro`)**.

---

## Sumário
- [BIG UPDATE `v0.2.0` — Vice City Edition](#-big-update-v020--vice-city-edition)
- [Médias Reais de FPS, Frametime e Ganhos Medidos](#-médias-reais-de-fps-frametime-e-ganhos-medidos)
- [Paleta Oficial Vice City (UI do Launcher)](#-paleta-oficial-vice-city-ui-do-launcher)
- [Hardware de Referência](#-hardware-de-referência)
- [Arquitetura do Projeto](#-arquitetura-do-projeto)
- [Travas de Segurança & Limitações Honestas](#-travas-de-segurança--limitações-honestas)
- [Início Rápido (Launcher & CLI)](#-início-rápido-launcher--cli)
- [Compilando do Código-Fonte](#-compilando-do-código-fonte)
- [Créditos e Aviso Legal](#-créditos-e-aviso-legal)

---

## 🌴 BIG UPDATE `v0.2.0` — Vice City Edition

Esta grande atualização reúne o **novo launcher desktop nativo em Direct2D** no tema oficial **Vice City**, **Same-Card Frame Generation na RX 580**, **Mesh-as-Vertex-Shader**, e os **5 novos pilares de engenharia** focados em estabilidade, corte de overhead de CPU 4C/8T, otimização GPU Polaris Wave64, governança de VRAM 8 GB / 16 GB DDR3 e streaming em HDD mecânico:

| Pilar | Destaque Técnico | Impacto Direto no Hardware Legado |
| :--- | :--- | :--- |
| **1 · Launcher Vice City Blindado** | Novo `KapemeroLauncher.exe` (Direct2D/DirectWrite nativo, **672 KB**, 0 runtimes externos, Bento Grid escuro) com I/O assíncrono fora da UI thread, leitura streaming de logs gigantes (`BufReader`), escrita atômica em `skip.txt`, isolamento de DLL proxy (`/DEPENDENTLOADFLAG:0x800`) e modo-jogo na bandeja (`IDLE` + `EmptyWorkingSet`). | **0% CPU ocioso/minimizado**, sem congelamentos com HDD adormecido, controle ao vivo de `@fg=1\|2\|3`, `@sharpen` e `@ambient`. |
| **2 · CPU 4C/8T & `mimalloc`** | Alocador global **`mimalloc 0.1.52`** (compilado sem AVX2) em `victory.exe`, eliminação de SipHash (`FastMap`/`FastSet` + buffers scratch `thread_local` limitados a 256 KiB em `shadow.rs`/`watch.rs`), Root Signatures planas sem `Box` por range e cache 4-way em 32 shards para `texture_layout`. | Menos contenção de heap nas 8 threads do i7-2600, menos fragmentação nos 16 GB DDR3 e preparo de frame mais estável (**0% impacto** na cache de shaders). |
| **3 · Polaris Wave64 Fast Paths** | **`VICTORY_MESH_VS=1`** (Mesh como Vertex Shader com `RwLock` 4-threads na pipeline library) + novo compute shader especializado **`[numthreads(1,1,1)]`** em `indirect.rs` (`VICTORY_INDIRECT_SINGLE_FAST=1`) sem `groupshared`/barreiras para registros únicos (validado bit-a-bit no D3D12 WARP). | Até **+20% FPS** após aquecimento Mesh-VS + redução de barreiras LDS na Wave64 da RX 580 (**0% invalidação** da cache do jogo). |
| **4 · Governança 8 GB VRAM + 16 GB DDR3** | Alívio de pressão 8 GB VRAM (`1,536 MiB` target reserve) + **Prioridades WDDM** (`SetResidencyPriority` auto-ON em ≤ 8 GB: `HIGH` targets, `NORMAL` heaps de textura, `LOW` L0/upload/staging) + trim dinâmico de `send::SPARE` (teto `32 MiB` sob pressão WDDM SHARED) + `VICTORY_ADAPTIVE_MIPS=1` opt-in. | **`-1,06 GB` de spill lento para a DDR3** (`5.208 → 4.144 MB`), menos stutters no barramento PCIe 2.0 e proteção contra OOM `0x8007000E`. |
| **5 · DirectStorage LRU + Telemetria** | Novo cache LRU particionado em 16 shards em RAM (**`32 MiB`** padrão via `VICTORY_DSTORAGE_INFLATE_CACHE_MB=32`) para requisições `zlib` repetidas, operando **acima** do `kapemero-hdd` (slab cache + elevador C-LOOK + cache SSD 23 GB) + telemetria opcional de 60 s (`VICTORY_MEM_IO_LOG=1`). | Hits em nanossegundos sem seeks extras no HDD mecânico nem reinflação `libdeflate` na CPU, preservando `kapemero-hdd` e a cache SSD intactos. |

---

## 📊 Médias Reais de FPS, Frametime e Ganhos Medidos

Todos os números abaixo foram **medidos diretamente na bancada real** (`Intel Core i7-2600` + `H61 PCIe 2.0` + `RX 580 2048SP 8 GB` + `16 GB DDR3` + `HDD mecânico` + `SSD Cache 23 GB`, `1280×720`, escala `0.67`, `--console series-s --preset kapemero-legacy`, mantendo **ScreenProbes, iluminação, áudio e rostos intactos**):

### Desempenho em Jogo (Nativo vs. Same-Card FrameGen na RX 580)

| Cenário | FPS Nativo (Real) | Com FrameGen 2x (Exibido) | Com FrameGen 3x (Exibido) | Observações Reais |
| :--- | :---: | :---: | :---: | :--- |
| **A Pé — Mundo Aberto 3D (Cache Quente)** | **3,8 – 5,0 FPS** *(mediana 4,00 · máx 5,50)* | **~7,6 – 10,0 FPS** | **~11,4 – 15,0 FPS** | `7.500–9.700 draws/frame` · `0` erros fatais / `0` TDR |
| **Dirigindo / Streaming Pesado no HDD** | **2,0 – 3,0 FPS** | **~4,0 – 6,0 FPS** | **~6,0 – 9,0 FPS** | Streaming contínuo de blocos no HDD + `kapemero-hdd` |
| **Menus / Tela de Carregamento** | **30,0 FPS** (`33,3 ms`) | **~60,0 FPS** (`16,7 ms` pacing) | **~90,0 FPS** | `0,0%` pixel fallback · `0` quadros repetidos |
| **1º Boot Frio com `VICTORY_MESH_VS=1`** | *~1,4 – 1,6 FPS temporário* | *~2,8 – 3,2 FPS* | — | Compila **~1.211 pipelines** `vs_mesh=true` uma única vez (salvo em cache; após aquecer, volta à média cheia + ganho Mesh-VS) |

### Ganhos de Latência de CPU, GPU e Memória Comprovados em Benchmark A/B

| Métrica | Antes (`v0.1.0-alpha`) | Depois (`v0.2.0 Big Update`) | Ganho Comprovado |
| :--- | :---: | :---: | :---: |
| **Tempo de Preparo CPU (`preparing`)** | `72,1 ms` (`copies 33,5 ms`) | **`39,1 ms`** (`copies 12,5 ms`) | **`-45,8%` menos CPU ms** (`VICTORY_PRELUDE_BATCH=1`) |
| **Spill em RAM Compartilhada (WDDM SHARED)** | `5.208 MB` | **`4.144 MB`** | **`-1,06 GB` menos tráfego DDR3/PCIe 2.0** |
| **Custo GPU do FrameGen Same-Card (3D)** | *Indisponível / caía no WARP* | **`2,0 ms / quadro interpolado`** | `flow 1,6 ms + interp 0,4 ms` · **`0,7%` fallback** |
| **Reuso de Root Signatures D3D12** | Recriação repetida | **`1.500 reusos` / `152–174` únicas** | Zero churn de criação (`VICTORY_ROOT_SIGNATURE_CACHE=1`) |
| **Estabilidade em Sessões Longas** | `546,9 s` (~9 min), `0` crashes | **`490,2 s` / `500,1 s` / `372,7 s`**, **`0` fatais** | **`0` OOM · `0` TDR (`0x887A`) · `0` `0xC000001D`** |
| **Preservação da Cache de Shaders** | `~2,12 GB` (43 arquivos) | **`~2,14 GB` preservada (0% wipe)** | Atualização segura sem recompilar toda a cache |
| **CPU do Launcher em Repouso / Jogo** | Polling contínuo | **`0,0%` CPU** (timers pausados + tray) | Libera 100% da CPU/RAM pro jogo ao clicar em **JOGAR** |

---

## 🎨 Paleta Oficial Vice City (UI do Launcher)

O novo **`KapemeroLauncher.exe`** segue uma hierarquia visual rigorosa em Bento Grid escuro para leitura limpa em alto contraste sem poluição visual:

| Cor | Hex | Papel na Interface |
| :--- | :---: | :--- |
| ![#090512](https://img.shields.io/badge/%20-%23090512-090512?style=flat-square) **Dark Void** | `#090512` → `#11071F` | Canvas principal com brilho ambiente radial sutil |
| ![#3B146B](https://img.shields.io/badge/%20-%233B146B-3B146B?style=flat-square) **Deep Violet** | `#3B146B` | Preenchimento glass dos cards e profundidade noturna |
| ![#7B208F](https://img.shields.io/badge/%20-%237B208F-7B208F?style=flat-square) **Purple** | `#7B208F` | Bordas sutis de containers e estados inativos |
| ![#C9349B](https://img.shields.io/badge/%20-%23C9349B-C9349B?style=flat-square) **Magenta** | `#C9349B` | Aba ativa, ícones selecionados e foco/hover |
| ![#F36A78](https://img.shields.io/badge/%20-%23F36A78-F36A78?style=flat-square) **Coral Pink / Coral** | `#F36A78` · `#F87572` | Badges `AO VIVO`, sliders e barras de progresso |
| ![#FFB456](https://img.shields.io/badge/%20-%23FFB456-FFB456?style=flat-square) **Orange / Warm Yellow** | `#FF9B55` · `#FFB456` | CTA principal **JOGAR** e acentos quentes de pôr do sol |

> **Perfis rápidos integrados no Launcher:** `Qualidade Intacta`, `Equilibrado RX 580` (`-2 ms GPU`), `Nuvens/Sombras Leves` (`-3 ms GPU`) e `Máximo FPS` (`-6 ms GPU / -300 MB VRAM`, escala `0.58`, aniso `2x`, `DROP_MIPS=2`). Todos preservam ScreenProbes e Clear.

---

## 🖥️ Hardware de Referência

| Componente | Especificação da Bancada Validada | Restrição Legada Superada |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011, 4C/8T) | Apenas AVX1/SSE4.2 — sem AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT |
| **Placa-mãe** | Biostar H61 (PCIe 2.0 x16) | Largura de banda limitada (~6 GB/s práticos CPU↔VRAM) |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | Apenas Wave64 — sem Mesh Shaders em hardware, sem DXR / Ray Tracing |
| **Memória** | 16 GB DDR3 + pagefile fixo de 32 GB em SSD | Forte pressão de commit RAM/VRAM em mundo aberto |
| **Armazenamento** | HDD mecânico (arquivos do jogo) + SSD (SO & cache) | Alta latência de seek em leituras paralelas DirectStorage |
| **SO** | Windows 10 x64 | D3D12 nativo via Agility SDK (`D3D12Core.dll` 1.620.2+) |

---

## 🧩 Arquitetura do Projeto

1. **Compatibilidade ISA Sandy Bridge ([`crates/kapemero-isa`](crates/kapemero-isa)):** Reescreve e traduz ~329k sítios de instruções ausentes no Sandy Bridge (AVX2, FMA3, F16C, BMI1/2, MOVBE, LZCNT/TZCNT) via patches in-place, code caves W^X de ±2 GiB e fallback VEH XSTATE lock-free (`31/31` testes em silício passando, Wave 7).
2. **Streaming HDD & 16 GB RAM ([`crates/kapemero-hdd`](crates/kapemero-hdd), [`victory-hle`](crates/victory-hle)):** Detecta HDDs mecânicos automaticamente para ativar leituras serializadas, slab cache singleflight de 512 KiB, elevador C-LOOK e cache SSD persistente — somados agora ao novo **cache LRU sharded de 32 MiB** para `zlib` (`dstorage_cache.rs`), `libdeflate 1.26.1` com dispatch SSE4.2/AVX1, `mimalloc 0.1.52`, 4 classes de prioridade DirectStorage, `VICTORY_ALLOC_WATCHED_KB`, `VICTORY_LISTS_PER_ALLOCATOR=16` e `VICTORY_SEGMENT_TIGHT=85`.
3. **Tradução D3D12 Polaris / RX 580 ([`victory-gpu`](crates/victory-gpu), [`victory-shader`](crates/victory-shader)):** Mesh-as-Vertex-Shader (`VICTORY_MESH_VS`), clamp indireto especializado `[numthreads(1,1,1)]` (`VICTORY_INDIRECT_SINGLE_FAST=1`), proteção anti-rostos-pretos (`VICTORY_KEEP_GPU_WRITTEN=1`, `VICTORY_PLACED_COPIED=1`), prioridades WDDM em targets/heaps/staging (`VICTORY_RESIDENCY_PRIORITY=1`), fast paths de gravação CPU (`OPT_VIEW_MIRROR`, `OPT_LIST_REUSE`, `OPT_RELEASE_HELD`, `PRELUDE_BATCH`, `shadow` sem SipHash + scratch `thread_local`, `texture_layout` em shards) e **Same-Card Frame Generation** (`VICTORY_IGPU_FG=2|3`).
4. **Launcher Nativo Direct2D ([`apps/kapemero-launcher`](apps/kapemero-launcher)):** Aplicativo nativo em Rust/Win32/Direct2D sem Electron/WebView2 (~672 KB), com 4 abas (`Jogar`, `Gráficos`, `Hardware`, `Logs`), pesquisa em tempo real, banner Vice City procedural (ou `banner.png|jpg` custom em `%LOCALAPPDATA%\victory-rx580\`), benchmark integrado e congelamento completo para a bandeja durante o jogo.
5. **Subsistema de Áudio ([`victory-hle`](crates/victory-hle)):** `VICTORY_AUDIO_MMCSS=1`, workers assíncronos Opus/DSP e conversor `XApuState` completo para chamadas.

---

## 🔒 Travas de Segurança & Limitações Honestas

O `KapemeroLauncher.exe` e os presets oficiais **travam de forma imutável** flags conhecidas por quebrar a RX 580 / 16 GB DDR3:
- `VICTORY_THIN=0` (`THIN=1` gera contenção severa de locks e pressão de heap em 4C/8T Sandy Bridge).
- `VICTORY_MESH_PACKED=0` (`MESH_PACKED=1` causa explosão de polígonos e deadlocks na RX 580 2048SP).
- `VICTORY_SKIP_CLEAR=0` e **ScreenProbes sempre ativas** (pular corrompe o céu e deixa interiores totalmente pretos).
- `VICTORY_KEEP_GPU_WRITTEN=1` e `VICTORY_PLACED_COPIED=1` (protegem mips escritos pela GPU, evitando rostos pretos).

### Limitações Honestas
- **Teto físico de um kit de 2011:** Traduzir ~329k instruções de console e preparar `7.500–9.700 draws/frame` em um i7-2600 + RX 580 + HDD mantém o teto realista com visuais íntegros em **3,8–5,5 FPS nativos** (alcançando **~8–15 FPS exibidos** com FrameGen 2x/3x e `2,0 ms` de custo GPU).
- **Validação em bancada de referência:** Todos os testes foram validados no kit descrito acima; combinações diferentes de placa-mãe/driver podem exigir pequenos ajustes de `render_scale` ou `drop_mips` pelo launcher.
- **PGO pronto para captura:** A infraestrutura `cargo xtask pgo` + `VICTORY_PGO_FLUSH=1` já está integrada para futuras compilações guiadas por perfil no Sandy Bridge.

---

## 🚀 Início Rápido (Launcher & CLI)

### Via `KapemeroLauncher.exe` (Recomendado)
1. Coloque o `D3D12Core.dll` (Microsoft Direct3D 12 Agility SDK 1.620.2+) em `.\D3D12\D3D12Core.dll` ao lado do `victory.exe`.
2. Execute **`KapemeroLauncher.exe`** em uma **sessão normal do Windows (NÃO como Administrador)** — *executar como Administrador isola o `AMD DxCache`*.
3. Na aba **Hardware**, aponte o executável do jogo (`game_scarlett_master.exe`) e o `victory.exe`.
4. Na aba **Jogar**, escolha um perfil (`Equilibrado RX 580`, `Nuvens/Sombras Leves` ou `Máximo FPS`), ajuste o **FrameGen (2x/3x)** se desejar e clique em **▶ JOGAR** (ou **Benchmark** para gerar o relatório na aba **Logs**).

### Via Linha de Comando (PowerShell Normal)
```powershell
Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force
.\play-kapemero-legacy.ps1 -GameDir "E:\Path\To\Game"
```

---

## 🛠️ Compilando do Código-Fonte

### Pré-requisitos
- Rust 1.88+ (toolchain MSVC `x86_64`) + Visual Studio 2022 Build Tools (C++ / Windows SDK; `.cargo/config.toml` já aplica `-C target-cpu=sandybridge` e MSVC C11 atomics para `libdeflate-sys`).
- DirectX 12 Agility SDK (`D3D12Core.dll`) em `target\release\D3D12\`.
- Recomendado em GPUs Polaris: `TdrDelay=10` e `TdrDdiDelay=10` no Registro do Windows.

### Build & Testes
```powershell
cargo test -p kapemero-launcher
cargo test -p kapemero-isa -p kapemero-hdd
cargo test -p victory-hle --lib dstorage
cargo build --release -p victory -p kapemero-launcher
```

---

## 📚 Documentação & Histórico
- **[Changelog Completo (v0.2.0 Big Update)](CHANGELOG.md)**
- **[Contributing](CONTRIBUTING.md)** | **[Security](SECURITY.md)** | **[Code of Conduct](CODE_OF_CONDUCT.md)**
- **Registros Históricos (Boots #1–#20):** [Arquitetura](docs/ARCHITECTURE.md), [Benchmarks](docs/benchmarks/BENCHMARKS.md), [Metodologia](docs/benchmarks/METHODOLOGY.md), [CSV Bruto](docs/benchmarks/raw-data/benchmarks.csv), [Log de Engenharia](docs/ENGINEERING_LOG.md), [Troubleshooting](docs/guides/TROUBLESHOOTING.md) e [Roadmap](docs/ROADMAP.md).

---

## ⚖️ Créditos e Aviso Legal

- **Licença:** GNU General Public License v3.0 ou posterior (`GPL-3.0-or-later`) — veja [LICENSE](LICENSE).
- **Créditos Upstream e Comunidade Open-Source:** Baseado no ecossistema **VIctory / larp** e pesquisas iniciais de **OldWolf**, com adaptações licenciadas sob GPL-3.0-or-later / MIT creditadas a **bymsec/victory-rx580**, **kalinizer/victory-polaris**, **ReTerryDavis/ReVIctory**, **lobomfz/VIctory-xmem**, **bgrenat/larp-gta**, **caiocpl/victory-low-end**, **DanShag/deVIant**, **larpcity/larp**, **skuza-oss/vodka**, **SpaYco/OceanDrive**, **Microsoft mimalloc** (MIT) e **libdeflate** (MIT).
- **Aviso Legal:** Este repositório e seus releases contêm **ZERO arquivos de jogo, ZERO assets, ZERO saves, ZERO caches de shaders e ZERO binários proprietários da Microsoft**.
