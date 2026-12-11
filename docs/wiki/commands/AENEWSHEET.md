---
summary: Cria uma folha DWG do projeto, vazia ou a partir de um modelo.
related: AESHEETPROPERTIES, AEPROJECTPROPERTIES, AEASSIGNIDS
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AENEWSHEET, preencha os campos e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Folha** | Número não vazio e único no projeto; inicial quantidade de folhas + 1. |
| **Descrição** | Descrição da nova folha. |
| **Pasta** | Vazia ou uma pasta já declarada nas propriedades do projeto. |
| **Desenho modelo** | Opcional; caminho de um desenho usado como modelo. |

## Resultado

Grava `sheets/<GUID>.dwg` com configurações efetivas, acrescenta a folha ao manifesto e solicita sua abertura.

## Limites

- Sem modelo, começa com um documento vazio.
- O modelo é lido do caminho informado.
- Um modelo não equivale a uma cópia com remapeamento comprovado de todos os GUIDs; conflitos devem ser corrigidos antes de reconstruir o índice.
- Falha entre gravação da folha e do manifesto não implica exclusão automática dos arquivos retidos.
