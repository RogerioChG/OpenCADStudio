---
summary: Cria uma função não colocada no banco lógico do projeto.
related: AEPLACEFUNCTION, AEUNPLACEFUNCTION, AEREBUILDINDEX
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Abra a página Funções planejadas e execute AEPLANFUNCTION; preencha e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Tag** | Identificação do dispositivo; obrigatória. |
| **Símbolo** | Definição da função; inicial HCR1; obrigatória. |
| **Descrição** | Texto de descrição inicial. |

## Resultado

Grava um dispositivo e uma função principal não colocada com GUIDs próprios no banco permanente.

## Limites

- Não insere um bloco no desenho. Para solicitar colocação, selecione a função e use AEPLACEFUNCTION.
- Tag já reservada por outra função do banco lógico é recusada sem distinguir maiúsculas. A existência do símbolo e a unicidade contra todos os desenhos ainda exigem validação própria; preencher o formulário não comprova colocação futura.
- Reconstruir somente o índice não deve remover essa função permanente.
