---
summary: Solicita desfazer de uma operação de projeto.
related: AEPROJUPDATE, AEPLACEFUNCTION, AEUNPLACEFUNCTION
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEPROJECTUNDO com um projeto ativo.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Consulta a pilha de desfazer da sessão e reverte a última alteração de projeto disponível, usando a rota de atualização persistida; pilha vazia não inicia operação.

## Limites

- As pilhas pertencem à sessão em memória; não há promessa de restaurar esse histórico ao fechar e reabrir o projeto.
- Exige desenhos salvos e sem conflito. Não equivale ao UNDO/REDO de uma aba nem a uma transação SQLite única abrangendo todos os arquivos.
- Conflitos externos e interrupções exigem recuperação explícita; fronteiras do histórico e repetição ainda dependem do aceite F1.
