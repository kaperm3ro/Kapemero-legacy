# Kapemero-legacy

**Projeto independente de engenharia de compatibilidade em Rust e Assembly x86_64 para rodar e estabilizar builds Xbox Series S de GTA VI em hardware legado (Intel Sandy Bridge de 2011 sem AVX2, AMD Polaris 8 GB, 16 GB DDR3 e HDD mecanico).**

Desenvolvido e mantido por **Kaper (`kaperm3ro`)**.

---

## Proposito do Projeto

Titulos compilados para consoles modernos (Zen 2 + RDNA 2 + NVMe) falham imediatamente em PCs antigos: CPUs de 2011 nao possuem AVX2, FMA3, F16C, BMI1/2 ou LZCNT; GPUs Polaris nao possuem Mesh Shaders nem Ray Tracing; 16 GB DDR3 estouram sob carga de streaming; e HDDs mecanicos travam com filas paralelas de DirectStorage.

O **Kapemero-legacy** resolve cada barreira com modulos proprios em Rust e Assembly, ja alcancando **4-5 FPS em 720p nativo** em cutscenes/exteriores 3D e **2,3-2,9 FPS** em interiores pesados de ~5.700 draws com 0 crashes e 0 TDRs na bancada de referencia.

## Bancada de Hardware Alvo (Validada)

| Componente | Especificacao Real | Barreira Superada pelo Kapemero-legacy |
| :--- | :--- | :--- |
| **CPU** | Intel Core i7-2600 (Sandy Bridge, 2011 - 4C/8T, AVX1/SSE4.2) | Sem AVX2, FMA3, F16C, BMI1/2, LZCNT/TZCNT, CLWB ou CLZERO |
| **Placa-Mae** | Biostar H61 (PCIe 2.0 x16) | Banda limitada de upload CPU para VRAM |
| **GPU** | AMD Radeon RX 580 2048SP 8 GB (Polaris / GCN 4.0) | Sem Mesh Shaders nativos, sem RT, driver Adrenalin 23.3.1 |
| **Memoria** | 16 GB DDR3 + Pagefile fixo de 32 GB em SSD (~48 GB commit) | Pressao severa de commit e paginacao |
| **Armazenamento** | HDD mecanico (assets do jogo) + SSD (cache persistente) | Latencia rotacional de seek em leituras DirectStorage |

---

## Status Atual do Projeto (Os 5 Pilares)

| Pilar | Modulo / Escopo | Status | O que ja entrega na pratica |
| :--- | :--- | :--- | :--- |
| **Pilar 1** | `crates/kapemero-isa` + `safecopy.rs` | **Concluido (100%)** | **95,6% de cobertura nativa** (`61.916` in-place + `318.521` code caves W^X para BMI1/2, FMA3 reg/mem/rsp/rip, F16C, AVX2 256-bit reg/mem, broadcasts, vpermps/d, shifts e fusao 4B branch-safe). **22/22 testes aprovados no silicio Sandy Bridge**, VEH lock-free (`unhandled=0`) e `safecopy` 100% AVX1. |
| **Pilar 2** | `crates/kapemero-hdd` | **Concluido (100%)** | Deteccao automatica de HDD rotacional, elevador C-LOOK, slab cache 512 KiB singleflight (128 MB) e cache persistente BLAKE3 em SSD (12 GB, ate 211 MB/s no boot quente). |
| **Pilar 3** | GPU Polaris & Entrada 3D | **Concluido (100%)** | Resolucao `1280x720` nativa (`VICTORY_RENDER_SCALE=1.0`), `VICTORY_UPSCALER=6` (fim do `0xC0000094`), economia de ~4,8-7,4 GB de VRAM com drop mips, 0 TDRs e preset integrado `--preset kapemero-legacy`. |
| **Pilar 4** | Otimizacao 3D & Iluminacao | **Reta Final (4-5 FPS atingidos)** | Build `--release` ThinLTO validado no Boot #16 (**4-5 FPS** em cutscenes/exterior e **2,3-2,9 FPS** em interiores de 5.7k draws; cache de shaders reduzido de 16 min para 40 s). Em ataque final: `copying back` (104-186 ms), alivio de RAM (19,3 GB em 16 GB DDR3), iluminacao no-RT/rostos pretos e onda final de VEH. |
| **Pilar 5** | Release Final & Distribuicao | **Planejado** | Empacotamento final, guia de usuario para hardware legado e benchmark final consolidado. |

Consulte o historico tecnico completo do Boot #1 ao Boot #16 em [docs/DIARIO_DE_ENGENHARIA.md](docs/DIARIO_DE_ENGENHARIA.md).

---

## Como Compilar e Executar (Alvo Sandy Bridge - Windows x64)

### Pre-requisitos
- Rust Toolchain (`rustc` 1.88+ MSVC x86_64) + Visual Studio 2022 Build Tools (C++ / Windows SDK).
- DirectX 12 Agility SDK (`D3D12Core.dll` 1.620.2+) na subpasta `D3D12/` ao lado do executavel.
- `TdrDelay=10` e `TdrDdiDelay=10` configurados no registro do Windows para GPUs Polaris.

### Compilacao (Producao ThinLTO)
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo build --release -p victory
```

### Execucao com Preset Unificado
```powershell
.\target\release\victory.exe run --preset kapemero-legacy "E:\Grand Theft Auto VI\game\game_scarlett_master.exe" --execute
```

### Validacao no Silicio (22 Testes Unitarios)
```powershell
$env:RUSTFLAGS = "-C target-cpu=sandybridge"
cargo test --release -p kapemero-isa
```

---

## Creditos, Base Tecnica e Aviso Legal

- **Creditos de Base:** Este projeto utiliza como base o runtime HLE/D3D12 do **victory-polaris** e as pesquisas iniciais do **OldWolf** e contribuidores da comunidade, mantendo integralmente a licenca original do repositorio.
- **Aviso Legal:** Este repositorio contem exclusivamente codigo-fonte aberto de traducao de ISA, streaming, gestao de memoria e documentacao tecnica. Nenhum executavel de jogo, asset ou arquivo proprietario e distribuido aqui.
