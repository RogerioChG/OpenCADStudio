---
summary: Move a folha selecionada para a posição seguinte da lista do projeto.
related: AEPREV, AENEXT, AESHEETPROPERTIES
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Selecione uma folha no Gerenciador e execute AEMOVESHEETDOWN.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Troca a folha com sua vizinha na ordem do manifesto, respeitando os limites da lista.

## Limites

- Não altera o número da folha nem renomeia o arquivo DWG/DXF.
- Requer uma folha selecionada; a ordem controla a navegação por AEPREV/AENEXT.
