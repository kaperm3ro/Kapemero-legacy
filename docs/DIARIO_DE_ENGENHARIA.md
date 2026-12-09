# Diario de Engenharia - Kapemero-legacy

Registro tecnico completo da evolucao do projeto na bancada **Intel Core i7-2600 + AMD Radeon RX 580 2048SP 8 GB + 16 GB DDR3 + HDD mecanico**.

---

## Linha do Tempo dos Boots

| Boot | Problema Enfrentado | Solucao Implementada | Resultado Medido |
| :--- | :--- | :--- | :--- |
| **Boot #1-#6** | Crash imediato `0xC000001D` (Illegal Instruction) por falta de AVX2/BMI no i7-2600. | Criacao da crate `kapemero-isa` com Layer 1 in-place (66.199 patches), Layer 3 code caves +/-2 GiB W^X e VEH lock-free sem `VirtualQuery`. | `unhandled=0` e 10/10 testes aprovados no silicio Sandy Bridge. |
| **Boot #7-#9** | Gargalo severo de seek no HDD mecanico e ~230M excecoes em lacos FMA3/libdeflate. | Criacao da crate `kapemero-hdd` (elevador C-LOOK + slab cache 512 KiB + cache persistente BLAKE3 em SSD) + code caves FMA3->AVX1 e fusao `lzcnt + xor 0x1F`. | Leitura efetiva de 211 MB/s no boot quente e 45,1% hit no slab cache. |
| **Boot #10** | Emulador travando descriptor sync em 87-980 ms/frame (~198M excecoes em `safecopy.rs`) e crash `0xC0000094` no frame 16.981. | Migracao de `victory_safe_merge`, `victory_safe_changed` e `differ` para AVX1 nativo + `VICTORY_TEXTURE_DROP_MIPS=1`. | Loading completo (~22 min), menus/ToS funcionais e diagnostico exato do crash do FSR4 (upscaler 7) em 720p. |
| **Boot #11** | Falha de largura de operando em `victory_safe_put` (`ymmword` -> `xmmword`) e congelamento de 10 s ao compilar 1.145 pipelines 3D a frio. | Finalizacao do `safecopy` 100% AVX1 (12/12 testes) + troca para `VICTORY_UPSCALER=6` em 1280x720. | Loading caiu 4x (para ~5m30s); venceu o crash `0xC0000094` e entrou na cena 3D (0,1 FPS). |
| **Boot #12** | Janela congelava por espera de 10.000 ms por pipeline e pressao de RAM nos 16 GB DDR3. | Ajuste de `VICTORY_LASTING_WAIT_MS=250`, 3 pipeline workers, `VICTORY_PIPELINE_BOOK=1`, `VICTORY_WINDOW_CAP_MB=512`, `VICTORY_STAGING_LIMITS=1` e `VICTORY_CARD_BUFFERS_MIN_MB=1`. | **Fechamento do Pilar 3:** 9 minutos estaveis em 3D (0,3-0,7 FPS, 0 stalls, 0 TDR, VRAM 3,7/6,6 GB, 1.711 pipelines mapeados). |

---

## O que esta acontecendo agora (Pilar 4 - Otimizacao 3D)

Os logs do Boot #12 provaram que a RX 580 2048SP nao e o gargalo (tempo real de GPU entre 35 ms e 42 ms, com ~2,9 GB de VRAM ainda livres). O FPS de 0,3-0,7 e causado por tres frentes que estamos atacando agora:

1. **Tempestade de 1,10 milhao de excecoes VEH/segundo no 3D:** 9 enderecos quentes no codigo 3D (`+0x4e53f94`, laco `+0x54c04b3..+0x54c04ec`, `+0x4e7e46f`, `+0x054be3f`, `+0x550ceb2` e `+0x3e58ca9`) estao consumindo cerca de metade da CPU em trocas de contexto. Proximo passo: baixar esses 9 pontos para code caves no `kapemero-isa`.
2. **Compilacao de pipelines ao vivo:** 1.169 pipelines 3D compilando durante a cutscene descartavam 568-846 draws/frame. Com os 1.711 pipelines agora registrados pelo Boot #12, estamos rodando pre-aquecimento offline (`victory warm --used`) antes do Boot #13.
3. **Pressao de RAM nos 16 GB DDR3:** Refinamento do cache de janelas e remocao do overhead do perfil `diag` no Pilar 5.
