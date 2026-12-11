---
summary: Abre a folha anterior na ordem do manifesto.
related: AEPROJECT, AEMOVESHEETUP, AEMOVESHEETDOWN
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Selecione a folha de referência no Gerenciador e execute AEPREV.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Solicita a abertura da folha anterior à selecionada, sem circular da última para a primeira.

## Limites

- A referência é a seleção do Gerenciador, não necessariamente a aba ativa.
- Sem seleção, a rota usa a posição inicial da lista; sem folhas não há desenho para abrir.
- Não altera a ordem nem salva os desenhos.
