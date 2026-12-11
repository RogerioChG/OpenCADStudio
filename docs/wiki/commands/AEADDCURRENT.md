---
summary: Copia o documento da aba ativa para uma nova folha do projeto.
related: AEADDDRAWINGS, AESAVEPROJECT, AEREBUILDINDEX
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Ative o desenho de origem e execute AEADDCURRENT.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Captura o documento em memória, migra IDs, aplica configurações efetivas, grava uma nova cópia DWG e acrescenta sua folha ao manifesto.

## Limites

- Inclui as alterações em memória da aba, mesmo que ainda não salvas na origem.
- A aba original não é redirecionada ao novo caminho por essa rota.
- O índice é marcado como desatualizado; ambiguidades de IDs impedem a inclusão.
