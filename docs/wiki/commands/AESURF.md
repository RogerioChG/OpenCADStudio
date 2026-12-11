---
summary: Abre a busca Surfer por tag ou código de sinal.
related: AEPROJECT, AEXREF, AEUPDATESIGREF
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite `AESURF`, informe o campo e aplique, ou passe a tag/código como argumento de linha de comando.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Tag ou código de sinal** | Texto que identifica o componente ou sinal procurado. |

## Resultado

Reúne correspondências de tag/código, sem distinguir maiúsculas, na ordem das folhas do manifesto e dos objetos encontrados. Uma consulta nova começa no primeiro resultado e solicita abertura da folha e destaque por GUID. Repetir a mesma consulta ou usar [AESURFCONT](AESURFCONT-Command) avança para o próximo resultado; depois do último, volta ao primeiro. O estado da sessão guarda consulta e posição.

## Limites

- A busca usa tag/código completo, com espaços externos removidos; não é uma busca por substring.
- A lista completa não é exibida como tabela; o status informa a posição e a contagem. Nenhuma correspondência gera mensagem de erro.
- Abertura/destaque assíncronos, folhas com alterações não salvas e preservação da sessão exigem validação integrada; não foram executados para esta documentação.
- O formulário não expõe navegação direta por handle ou GUID.
