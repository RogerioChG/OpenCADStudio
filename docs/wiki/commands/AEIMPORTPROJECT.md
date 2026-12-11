---
summary: Restaura um pacote ZIP nativo em um destino de projeto livre.
related: AEZIPPROJECT, AECOPYPROJECT, AEOPENPROJECT
---

> **Em desenvolvimento (F1).** Disponível somente em compilações com a feature opt-in `electrical-project`. A descrição segue as rotas presentes no código; não declara validação integrada, F1 concluída ou liberação de AppImage.

## Uso

Digite AEIMPORTPROJECT, escolha um ZIP criado por AEZIPPROJECT e selecione o destino .ocep.

## Parâmetros

| Campo | Uso |
| --- | --- |
| **Pacote** | ZIP com project.ocep e todas as fontes internas declaradas. |
| **Destino** | Projeto novo, sem substituir manifesto ou arquivos já existentes. |

## Resultado

Solicita restauração das fontes declaradas, preservando identidade do projeto e dados permanentes; carrega a sessão restaurada.

## Limites

- Preservar identidade difere de AECOPYPROJECT, que cria um dono novo.
- Entradas inseguras, links simbólicos, caminhos duplicados, fontes obrigatórias ausentes e pacote maior que os limites são recusados.
- O leitor limita o ZIP e o conteúdo expandido a 512 MiB e até 4.096 entradas.
- Erro após publicar parte dos arquivos não implica apagá-los automaticamente: preservar evidências para recuperação.
- Restaurar em outra pasta e tratar dependências externas ausentes requer aceite integrado F1.
