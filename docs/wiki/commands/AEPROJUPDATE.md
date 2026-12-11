---
summary: Abre a atualização do projeto para renumeração, referências e carimbo.
related: AEUTILITIES, AEUPDATETITLEBLOCK, AEPROJECTUNDO
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEPROJUPDATE, configure os campos e aplique.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Número inicial** | Inteiro; inicial 1. |
| **Renumerar componentes (1/0)** | 1 solicita renumeração de componentes; 0 desativa. |
| **Renumerar fios (1/0)** | 1 solicita renumeração de fios; 0 desativa. |
| **Atualizar referências (1/0)** | 1 solicita atualização de referências; 0 desativa. |

## Resultado

Prepara alterações das folhas: associação de pais/contatos por tag, numeração das redes elegíveis com criação de marcadores ausentes, referências entre folhas/setas e aplicação do carimbo; publica por tarefa persistida.

## Limites

- A rota exige desenhos do projeto sem alterações não salvas e recusa conflitos de edição. Falhas entre arquivos e banco deixam tarefas para recuperação explícita.
- O número inicial é interpretado como inteiro sem sinal; texto inválido usa 1. Somente o texto 1 ativa cada opção.
- A numeração considera redes elegíveis com pinos e pode criar marcadores ausentes. Números fixos da rede são usados e conflitos entre sinais conectados são recusados; unicidade global com todas as reservas e tratamento de tags fixas ainda exigem aceite F1.
- O carimbo é solicitado também quando as três opções estão desativadas. Argumentos inline não substituem o formulário.
- O índice pode ficar desatualizado após uma operação; confira as mensagens e use AEREBUILDINDEX. Desfazer/refazer de projeto usa comandos próprios e ainda requer validação integrada.
