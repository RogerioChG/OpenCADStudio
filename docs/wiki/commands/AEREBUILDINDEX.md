---
summary: Reconstrói o índice derivado do projeto sem recriar seus bancos permanentes.
related: AEASSIGNIDS, AESAVEPROJECT, AEPLANFUNCTION
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEREBUILDINDEX; o comando não pede campos.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Monta contribuições das folhas e substitui o índice quando todas as fontes necessárias podem ser lidas.

## Limites

- Folhas abertas usam o documento em memória; fechadas usam o arquivo. Uma projeção não salva deixa o índice marcado como desatualizado.
- IDs ausentes, inválidos, ambíguos ou duplicados impedem a indexação; a mensagem pode orientar AEASSIGNIDS.
- Funções não colocadas, tarefas e catálogos pertencem aos dados permanentes, não devem ser apagados para reconstruir o índice.
- Equivalência entre índice completo/incremental e descarte de sessão ainda exigem aceite F1 integrado.
