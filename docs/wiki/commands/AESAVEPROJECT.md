---
summary: Salva alterações de desenhos abertos do projeto e atualiza o índice.
related: AEREBUILDINDEX, AEZIPPROJECT, AECLOSEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Execute AESAVEPROJECT com o projeto ativo.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Lê as fontes do projeto, grava as folhas abertas com alterações e atualiza as contribuições do índice.

## Limites

- Desenhos fechados são lidos dos arquivos; a rota não equivale a salvar todas as abas fora do projeto.
- Conflitos de edição, necessidade de Salvar como ou mudanças externas podem impedir a gravação.
- As gravações das folhas e do banco são etapas distintas; não se promete uma única transação ou um único UNDO para esse comando.
- Em erro, o índice é marcado como desatualizado. Não apague o banco lógico para tentar recuperá-lo.
