---
summary: Importa a lista de folhas de um WDP para o projeto nativo ativo.
related: AEEXPORTWDP, AENEWPROJECT, AEADDDRAWINGS
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Crie/abra o projeto nativo, execute AEIMPORTWDP e escolha um arquivo .wdp.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **WDP** | UTF-8 (com ou sem BOM) ou UTF-16 LE/BE com BOM; desenhos referenciados devem estar disponíveis. |

## Resultado

Mescla padrões, substitui a descrição do projeto e copia as folhas referenciadas para os caminhos internos do projeto, preservando seu banco lógico.

## Limites

- As referências são relativas à pasta do WDP.
- Aceita propriedades *[n], ?[n], +[n], seções/subseções, descrições de folha, =====SUB= e ====REF; entradas não suportadas geram erro.
- Não é abertura de um banco Access nem importação de todos os catálogos e recursos do AutoCAD Electrical.
- Falhas parciais podem deixar cópias retidas; não se promete rollback automático de todos os arquivos.
