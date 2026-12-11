---
summary: Solicita retirar a representação da função selecionada sem perder seus dados lógicos.
related: AEPLACEFUNCTION, AEPLANFUNCTION, AEPROJECTUNDO
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Selecione uma função na página Funções planejadas e execute AEUNPLACEFUNCTION.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Localiza a representação pelo GUID na folha vinculada, copia seus atributos para as propriedades lógicas da função e prepara sua remoção do desenho, mantendo a função como não colocada por tarefa persistida.

## Limites

- Não apaga o dispositivo ou a função permanente. Se a representação esperada não existe, retorna erro e preserva o desenho.
- Não promete recompor ou curar fios que o símbolo tenha interrompido.
- Exige desenhos salvos; sincronização com abas abertas, recuperação e desfazer/refazer exigem validação integrada.
