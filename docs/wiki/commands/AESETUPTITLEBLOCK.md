---
summary: Grava o mapeamento de atributos do carimbo no projeto.
related: AEUPDATETITLEBLOCK, AEPROJECTPROPERTIES
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AESETUPTITLEBLOCK, informe o mapeamento e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Mapeamento** | Pares ATRIBUTO=campo separados por ponto e vírgula; por exemplo TITULO=PROJECT_NAME;FOLHA=SHEET_NUMBER. |

## Resultado

Armazena os pares no manifesto; nomes dos atributos são convertidos para maiúsculas.

## Limites

- O parser exige = e atributo não vazio. Campos diretos usados pelo atualizador: PROJECT_NAME, PROJECT_DESCRIPTION, SHEET_NUMBER, SHEET_DESCRIPTION e DRAWING.
- Outros nomes são procurados nas configurações efetivas da folha; nome ausente resulta em texto vazio. Confira o mapeamento antes de atualizar.
- Gravar o mapeamento não altera os blocos do desenho. Não equivale à importação completa de WD_TB ou arquivo .wdt.
