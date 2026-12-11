---
summary: Solicita a atualização dos carimbos usando o mapeamento do projeto.
related: AESETUPTITLEBLOCK, AEPROJUPDATE
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Configure AESETUPTITLEBLOCK e execute AEUPDATETITLEBLOCK.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Prepara a atualização de atributos em referências de bloco sem registro elétrico que já possuam ao menos um atributo mapeado, exceto WD_M, e encaminha as alterações por tarefa persistida.

## Limites

- A seleção atual não é limitada a um nome de bloco de carimbo: pode alcançar outros blocos não elétricos que compartilhem atributos mapeados. Revise o mapeamento antes de aplicar.
- Resolve PROJECT_NAME, PROJECT_DESCRIPTION, SHEET_NUMBER, SHEET_DESCRIPTION e DRAWING, ou uma chave das configurações efetivas; chave ausente produz texto vazio.
- Exige desenhos salvos e compartilha os limites de recuperação e validação de AEPROJUPDATE.
- O mapeamento é salvo por AESETUPTITLEBLOCK; não há parâmetro inline de nome de bloco nesta rota.
