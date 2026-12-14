# 03: Selecionar regiões com Print Screen

Status: ready-for-agent
Execução: implemented
Blocked by: 01, 02

Fonte: [spec](../spec.md), histórias 4–11, 19–25.

## Entrega e aceite

Congelar a tela, selecionar e cancelar sem interferência do Windows, com DPI por monitor. Validar recorte físico, mudanças de tela, concorrência, uso de recursos e latência dos dois fluxos.

## Evidências

59abe874e0: seleção interativa e cancelamento testados em Windows 11. Esc e área vazia preservaram o clipboard. Recorte real nas duas direções e inspeção visual da moldura e das dimensões.
