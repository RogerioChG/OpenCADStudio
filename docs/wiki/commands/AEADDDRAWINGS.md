---
summary: Copia desenhos DWG/DXF selecionados para o projeto ativo.
related: AEADDCURRENT, AENEWSHEET, AEREBUILDINDEX
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEADDDRAWINGS e escolha um ou mais arquivos DWG/DXF.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Arquivos** | Desenhos de origem acessíveis pelo seletor de arquivos. |

## Resultado

Cria cópias em `sheets/<GUID>.dwg` ou .dxf, acrescenta folhas ao manifesto e marca o índice como desatualizado.

## Limites

- Os arquivos de origem são preservados; isso não é um vínculo direto ao caminho externo.
- A cópia recebe migração de IDs e configurações efetivas do projeto; partes de escada ambíguas são recusadas.
- Uma falha após copiar arquivos pode deixar arquivos retidos; não se promete rollback atômico de todo o lote entre desenhos e manifesto.
- Reconstrua o índice após alterar a lista de folhas.
