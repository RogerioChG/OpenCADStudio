---
summary: Pede confirmação nominal para a rota de arquivamento do projeto.
related: AEZIPPROJECT, AECLOSEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Execute AEDELETEPROJECT e digite exatamente o nome do projeto no campo de confirmação.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Confirmação** | Nome do projeto ativo, respeitando maiúsculas, espaços e demais caracteres. |

## Resultado

Grava OCS_ARCHIVED=1 nos padrões do manifesto e solicita o fechamento da sessão, preservando desenhos e dados permanentes.

## Limites

- Arquivar não é apagar arquivos: o comando não remove bancos, desenhos ou manifesto.
- O estado arquivado é um marcador no manifesto; não pressupor bloqueio permanente de reabertura ou remoção da lista de recentes.
- Nome diferente do nome ativo é recusado sem iniciar o arquivamento. O fluxo ainda exige aceite integrado.
