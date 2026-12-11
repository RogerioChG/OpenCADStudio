---
summary: Solicita colocar a função planejada selecionada em uma folha.
related: AEPLANFUNCTION, AEUNPLACEFUNCTION, AEPROJECTUNDO
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Selecione a folha na página Folhas e a função na página Funções planejadas; execute AEPLACEFUNCTION, informe X/Y e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **X** | Coordenada X finita em unidades do desenho; inicial 0. |
| **Y** | Coordenada Y finita em unidades do desenho; inicial 0. |

## Resultado

Prepara a inserção do símbolo na folha selecionada, nas coordenadas X/Y informadas, com a escala efetiva da folha, camada SYMS, GUID de representação novo e vínculo FUNCTION ao GUID da função; encaminha desenho/banco por tarefa persistida.

## Limites

- A função deve estar não colocada e o símbolo deve existir na biblioteca. Coordenadas inválidas ou não finitas são recusadas.
- A rota usa um formulário de coordenadas; não há seleção interativa de ponto nem reconexão automática de fios nessa colocação.
- Exige desenhos do projeto sem alterações não salvas e sem conflito de edição. Recuperação e desfazer/refazer ainda exigem aceite integrado.
