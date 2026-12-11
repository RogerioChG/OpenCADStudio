---
summary: Solicita uma cópia independente do projeto com novo dono lógico.
related: AEZIPPROJECT, AEIMPORTPROJECT, AESAVEPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Salve as folhas do projeto e execute AECOPYPROJECT; escolha o destino .ocep.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Captura o pacote do projeto e solicita cópia com novo GUID de projeto, novos nomes de banco lógico/índice e nome acrescido de copy.

## Limites

- A cópia conserva GUIDs e vínculos internos; novo GUID do projeto não significa renovar cada objeto.
- O destino deve estar livre. A rota não oferece ainda modelo personalizado de renomeação de todas as folhas.
- Folhas abertas com alterações impedem copiar. Tarefas pendentes e erros de recuperação podem impedir o remapeamento.
