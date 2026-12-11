---
summary: Avança de forma cíclica pelos resultados da consulta Surfer da sessão.
related: AEPROJECT, AEXREF, AEUPDATESIGREF
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Após uma busca por [AESURF](AESURF-Command), execute `AESURFCONT` para avançar. Sem consulta anterior, abre o formulário de busca. Um argumento de linha de comando pode informar a tag/código.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Tag ou código de sinal** | Texto que identifica o componente ou sinal procurado. |

## Resultado

Reutiliza a consulta guardada na sessão, reúne as correspondências atuais e avança a posição, com retorno ao primeiro resultado depois do último. Solicita abertura da folha e destaque pelo GUID da correspondência. Uma consulta diferente começa na primeira correspondência; igualdade de tag/código não distingue maiúsculas.

## Limites

- A continuação usa consulta e posição da sessão, sem lista completa em tabela ou cursor persistente no manifesto.
- Nenhuma correspondência gera mensagem de erro. Alterações nas folhas podem mudar o conjunto e a ordem dos resultados.
- Abertura/destaque assíncronos, folhas com alterações não salvas e preservação da sessão exigem validação integrada; não foram executados para esta documentação.
- O formulário não expõe navegação direta por handle ou GUID.
