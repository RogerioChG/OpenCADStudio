---
summary: Cria um manifesto .ocep e o banco lógico permanente do projeto.
related: AEOPENPROJECT, AEPROJECTPROPERTIES, AENEWSHEET
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AENEWPROJECT; um caminho opcional após o nome do comando preenche Arquivo do projeto. Informe os campos e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Nome** | Nome não vazio do projeto; inicial Project. |
| **Arquivo do projeto** | Caminho terminado em .ocep. Pode ser informado entre aspas; vazio abre o seletor de destino. |

## Resultado

Cria o manifesto e um banco `<GUID>.data.db` associado ao GUID do novo projeto; o índice derivado usa `<GUID>.index.db` e é separado.

## Limites

- O diretório de destino deve existir. Projeto/banco existentes são recusados.
- Se a publicação do manifesto falhar após criar o permanente, o erro informa o arquivo retido para recuperação.
