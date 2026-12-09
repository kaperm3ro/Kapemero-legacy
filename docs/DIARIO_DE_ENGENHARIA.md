# Diario de Engenharia - Kapemero-legacy

Registro tecnico completo da evolucao do projeto na bancada **Intel Core i7-2600 + AMD Radeon RX 580 2048SP 8 GB + 16 GB DDR3 + HDD mecanico**.

---

## Linha do Tempo dos Boots (Boot #1 ao Boot #16)

| Boot | Gargalo Enfrentado | Solucao Implementada | Resultado Medido |
| :--- | :--- | :--- | :--- |
| **Boot #1-#6** | Crash imediato `0xC000001D` por falta de AVX2/BMI no i7-2600. | Crate `kapemero-isa` com Layer 1 in-place (66k patches), Layer 3 code caves W^X e VEH lock-free. | `unhandled=0` e 10/10 testes aprovados no silicio. |
| **Boot #7-#9** | Seek severo no HDD mecanico e ~230M excecoes em FMA3/libdeflate. | Crate `kapemero-hdd` (C-LOOK + slab cache 512 KiB + cache BLAKE3 em SSD) + caves FMA3 e fusao `lzcnt+xor 0x1F`. | 211 MB/s no boot quente e 45,1% hit no slab cache. |
| **Boot #10-#11** | `safecopy.rs` em AVX2 (87-980 ms/frame) e crash `0xC0000094` do FSR4 em 720p. | `safecopy` 100% AVX1 nativo + `VICTORY_UPSCALER=6` em 1280x720. | Loading caiu 4x (5m30s); venceu `0xC0000094` e entrou no 3D (0,1 FPS). |
| **Boot #12** | Janela congelava por 10 s compilando pipelines a frio e pressao nos 16 GB DDR3. | `VICTORY_LASTING_WAIT_MS=250`, `WINDOW_CAP_MB=512`, `STAGING_LIMITS=1` e `PIPELINE_BOOK=1`. | **Fim do Pilar 3:** 9 min estaveis em 3D (0,3-0,7 FPS, 0 TDR, 1.711 pipelines registrados). |
| **Boot #13** | 568-846 draws descartados/frame por compilacao ao vivo; imagem borrada (escala 2/3 = 480p). | Pre-aquecimento offline `victory warm --used` (1.708 + 871 = 2.579 pipelines em DxcCache). | 6h39m estaveis em 3D (0 crashes, 0 TDR, 4.580-5.776 draws/frame, `dropped 0`, 0,6 FPS). |
| **Boot #14** | 1,25M excecoes VEH/s nos 11 top RIPs 3D (vbroadcastss 256b, andn [mem], vpermps, 4B AVX2, vfnmsub) e borrrao 480p. | Mega-Patch ISA v2 (15/15 testes no silicio) + `--preset kapemero-legacy` com `VICTORY_RENDER_SCALE=1.0`. | **Salto de 2x-3x:** 1,0-2,0 FPS estaveis em 720p nativo; 290.284 caves (`remaining_veh=46.544`). |
| **Boot #15** | Onda 2 de VEH (laÃ§os 4B AVX2 colados, `vpermd`, `vshift ymm, xmm`) e trava global no profiler VEH. | Patch ISA v3 (18/18 testes) com fusao 4B AVX2+AVX2, amostragem 1/64 no `veh.rs` e `CARD_WINDOWS_MB=1024`. | **2,6-2,8 FPS** em 4.200 draws (352-388 ms/frame); 295.958 caves (`remaining_veh=39.675`). |
| **Boot #16** | F16C (`vcvtph2ps/ps2ph`), FMA3 `[rsp]/[rip]`, AVX2 `[mem]`, 16 min para carregar shaders e overhead do perfil `diag`. | Patch ISA v4 (**22/22 testes**, 0 warnings), `VICTORY_DENORMALS=1`, 4 pipeline workers e compilacao `--release` ThinLTO. | **Marco 4-5 FPS** em cutscene/exterior 3D (218-227 ms) e 2,3-2,9 FPS em interiores de 5.7k draws; **318.521 caves (95,6% nativo, remaining_veh=17.086)**; cache drenado em 40 s. |

---

## Proximos Alvos (Reta Final do Pilar 4)

1. **Reduzir `copying back` (103,8-185,8 ms/frame):** Principal gargalo remanescente nos interiores pesados de 5.7k draws, custando quase metade do tempo total do frame enquanto a RX 580 gasta 8,3-13,1 ms.
2. **Alivio nos 16 GB DDR3:** Reduzir os ~7 GB paginados em swap (`proc_priv=19,37 GB`, `ws=12,38 GB`) e os 728 MB retidos em `[3]send`.
3. **Mitigacao de Iluminacao no-RT (Polaris):** Isolar causa das manchas pretas em pele sob sol direto (testar `HALF_SHADOW=0`, `AMBIENT_FAST=0` e `AMBIENT_FLOOR`) e aquecer os 427 novos pipelines descobertos no prologo.
4. **Onda Final de VEH (~651k/s):** Rebaixar os 7 novos `top_rips` remanescentes (`0x4F3CAA1`, `0x55285B1/BA` e `0x4F340DC..105`).
