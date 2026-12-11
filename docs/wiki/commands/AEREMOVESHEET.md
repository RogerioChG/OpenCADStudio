---
summary: Remove a folha selecionada da lista do projeto, preservando seu arquivo.
related: AEADDDRAWINGS, AEREBUILDINDEX, AEDELETEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Selecione a folha no Gerenciador e execute AEREMOVESHEET.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Grava o manifesto sem a folha selecionada.

## Limites

- A rota não apaga o arquivo DWG/DXF do disco e não fecha sua aba.
- Não confundir com apagar um projeto; verifique o índice depois de mudar a lista de folhas.
- A remoção de referências lógicas dependentes requer validação própria da operação de projeto.
