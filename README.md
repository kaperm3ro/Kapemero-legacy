# Kapemero-legacy

**Projeto independente de engenharia de compatibilidade em Rust e Assembly x86_64 para rodar e estabilizar o build Xbox Series S de GTA VI em hardware legado (CPUs Sandy Bridge de 2011 sem AVX2, GPUs Polaris de 8 GB, 16 GB DDR3 e HDD mecanico).**

Desenvolvido e mantido por **Kaper (`kaperm3ro`)**.

---

## Proposito do Projeto

Executar titulos compilados para arquitetura moderna de console (Zen 2 + RDNA 2 + SSD NVMe) em um PC antigo normalmente falha na primeira instrucao: CPUs de 2011 nao possuem AVX2, FMA3, BMI1/2 ou LZCNT; GPUs Polaris nao possuem Mesh Shaders nem Ray Tracing; 16 GB de DDR3 estouram sob carga de streaming; e HDDs mecanicos travam sob filas paralelas de DirectStorage.

O **Kapemero-legacy** ataca cada um desses gargalos com modulos proprios em Rust e Assembly, transformando uma maquina legada em uma bancada funcional capaz de carregar o jogo completo, passar pelos menus e entrar em renderizacao 3D continua.

## Bancada de Hardware Alvo (Validada)

| Componente | Especificacao Real | Barreira Superada pelo Kapemero-legacy |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011 - 4C/8T, AVX1/SSE4.2) | Sem AVX2, FMA3, BMI1/2, F16C, LZCNT/TZCNT, CLWB ou CLZERO |
| **Placa-Mae** | Biostar H61 (PCIe 2.0 x16) | Banda limitada de transferencia CPU para GPU |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | Sem Mesh Shaders nativos, sem RT, driver Adrenalin 23.3.1 |
| **Memoria** | 16 GB DDR3 + Pagefile fixo de 32 GB em SSD (~48 GB commit) | Pressao extrema de memoria e controle de paginacao |
| **Armazenamento** | HDD mecanico (arquivos do jogo) + SSD (cache persistente) | Latencia de seek rotacional em leituras DirectStorage |

---

## Status Atual do Projeto (Os 5 Pilares)

| Pilar | Modulo / Escopo | Status | O que faz na pratica |
| :--- | :--- | :--- | :--- |
| **Pilar 1** | `crates/kapemero-isa` + `safecopy.rs` | **Concluido (99%)** | Traducao binaria estatica (Layer 1) + code caves +/-2 GiB W^X (Layer 3) para BMI1/2, FMA3, AVX2->AVX1 e LZCNT; VEH lock-free (`unhandled=0`); rotinas internas do emulador migradas para AVX1 nativo. |
| **Pilar 2** | `crates/kapemero-hdd` | **Concluido (100%)** | Deteccao automatica de HDD rotacional, serializacao de leitura com elevador C-LOOK, slab cache 512 KiB singleflight (128 MB) e cache persistente BLAKE3 em SSD (12 GB, ate 211 MB/s no boot quente). |
| **Pilar 3** | GPU Polaris + Entrada no 3D | **Concluido (100%)** | Resolucao 1280x720 com `VICTORY_UPSCALER=6` (fim do crash `0xC0000094`), economia de ~6,6-7,4 GB de VRAM com drop mips, teto de espera de pipeline em 250 ms e 9 minutos estaveis em 3D no Boot #12. |
| **Pilar 4** | Otimizacao 3D (Meta 5-10+ FPS) | **Em Andamento** | Pre-compilacao offline de pipelines (`warm --used`), eliminacao dos 9 `top_rips` quentes do 3D (~1,1M excecoes/s) via code caves e ajuste fino de RAM nos 16 GB DDR3. |
| **Pilar 5** | Release Final & Preset Unificado | **Planejado** | Build `--release` limpo (sem overhead de diagnostico) e flag integrada `--preset kapemero-legacy`. |

Para acompanhar o historico detalhado de cada boot, bugs corrigidos e metricas coletadas em bancada, consulte [docs/DIARIO_DE_ENGENHARIA.md](docs/DIARIO_DE_ENGENHARIA.md).

---

## Como Compilar (Alvo Sandy Bridge - Windows x64)

### Pre-requisitos
- Rust Toolchain (`rustc` MSVC x86_64) + Visual Studio 2022 Build Tools (C++ / Windows SDK).
- DirectX 12 Agility SDK (`D3D12Core.dll` 1.620.2+) na subpasta `D3D12/` ao lado do binario.
- `TdrDelay=10` e `TdrDdiDelay=10` configurados no registro do Windows para GPUs Polaris.

### Compilacao
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo build --profile diag --features diagnostics -p victory
```

### Validacao no Silicio (Testes Unitarios)
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo test --release -p kapemero-isa
cargo test --release -p victory-gpu safecopy
```

---

## Creditos, Base Tecnica e Aviso Legal

- **Creditos de Base:** Este projeto e construido sobre o runtime base de emulacao D3D12/HLE do **victory-polaris** e as pesquisas iniciais do **OldWolf** e contribuidores da comunidade. Todos os direitos da base original seguem a licenca presente neste repositorio.
- **Aviso Legal:** Este repositorio contem exclusivamente codigo-fonte aberto de traducao de ISA, streaming, gerenciamento de memoria e documentacao tecnica. Nenhum executavel de jogo, asset ou arquivo proprietario e distribuido aqui.
