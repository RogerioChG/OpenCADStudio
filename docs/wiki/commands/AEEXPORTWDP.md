---
summary: Exporta a estrutura compatível do projeto para WDP Unicode.
related: AEIMPORTWDP, AEZIPPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEEXPORTWDP e escolha o destino.

## Parâmetros

Sem parâmetros próprios de linha de comando; usa o projeto e, quando indicado, a seleção do Gerenciador.

## Resultado

Produz WDP UTF-16 LE com BOM e linhas CRLF com descrições, propriedades WDP preservadas, seções/subseções e caminhos das folhas.

## Limites

- Mostra aviso de que WDP não contém funções lógicas nativas, tarefas pendentes, vínculos GUID ou catálogos completos; mantenha .ocep e o pacote nativo.
- Exporta o manifesto, não copia automaticamente todos os DWGs para o destino do WDP.
- Não substitui AEZIPPROJECT como cópia completa.
