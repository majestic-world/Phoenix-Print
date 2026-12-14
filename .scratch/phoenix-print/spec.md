# Phoenix Print — captura rápida de região e janela no Windows

Status: ready-for-agent

## Problem Statement

A espera entre pressionar Print Screen e poder selecionar uma região interrompe o trabalho. Para compartilhar apenas um aplicativo, recortar o desktop também não basta: o retângulo pode carregar pixels de outras janelas nos cantos arredondados. Preencher esses cantos de preto ou reduzir a imagem para escondê-los exige edição posterior e altera o resultado.

## Solution

Manter o Phoenix Print, escrito em Rust, pronto na bandeja do Windows. Print Screen substitui a captura padrão por uma seleção retangular sobre a tela congelada. Alt + Print Screen captura diretamente a janela em foco, sem seleção. O resultado fica pronto para colar e pode ser salvo como PNG pelo menu da bandeja.

O PNG da janela preserva as dimensões físicas da moldura visível, sem margem nem sombra externa. Em uma janela de 1200 × 700 px, por exemplo, o resultado continua com 1200 × 700 px. Os pixels fora da silhueta são transparentes, os de transição preservam a suavidade da borda e o preto legítimo continua preto.

## User Stories

1. Como usuário do Windows, quero iniciar o Phoenix Print sem abrir console ou janela principal, para manter meu espaço de trabalho livre.
2. Como usuário, quero encontrar uma única instância na bandeja, mesmo após abrir o executável novamente, para evitar capturas duplicadas.
3. Como usuário, quero que o ícone reapareça quando o Explorer reiniciar, para continuar acessando o menu.
4. Como usuário, quero pressionar Print Screen em outro aplicativo e iniciar a seleção imediatamente, sem abrir também a Ferramenta de Captura do Windows.
5. Como usuário, quero ver a tela congelada antes da seleção, para capturar o conteúdo que vi ao pressionar a tecla.
6. Como usuário, quero ver uma mira, o exterior escurecido e as dimensões em pixels, para enquadrar o recorte com precisão.
7. Como usuário, quero arrastar a partir de qualquer canto, para selecionar o mesmo retângulo em qualquer direção.
8. Como usuário de vários monitores, quero selecionar uma região que atravesse telas com escalas diferentes, para obter os pixels originais sem deslocamento ou redimensionamento.
9. Como usuário, quero soltar o botão e colar a região sem cursor, escurecimento ou marcações, para dispensar um editor.
10. Como usuário, quero cancelar com Esc ou soltar sem formar uma área válida, para manter intacto o conteúdo anterior da área de transferência.
11. Como usuário, quero que segurar a tecla ou acionar outro atalho durante a seleção não abra outra captura, para não perder o enquadramento.
12. Como usuário, quero pressionar Alt + Print Screen e obter a janela que estava em foco naquele instante, para dispensar uma seleção manual.
13. Como usuário, quero preservar a barra de título e a moldura visível, sem sombra, margem, cursor ou outras janelas, para compartilhar somente o aplicativo.
14. Como usuário, quero que a largura e a altura do PNG coincidam com as da janela visível em pixels físicos, para manter a imagem em escala real.
15. Como usuário, quero colar uma janela arredondada tanto em fundo claro quanto escuro sem halos nem resíduos do desktop, para não precisar retocar os cantos.
16. Como usuário de temas escuros, quero preservar áreas pretas do aplicativo, para não criar transparência indevida.
17. Como usuário, quero preservar cantos retos em janelas quadradas, maximizadas ou encaixadas com bordas retas, para não perder conteúdo.
18. Como usuário de aplicativos personalizados, quero preservar a transparência nativa quando disponível, para respeitar a forma original da janela.
19. Como usuário, quero colar a captura com Ctrl + V sem diálogo de confirmação, para continuar trabalhando no aplicativo de destino.
20. Como usuário, quero que cada captura de região ou janela seja salva automaticamente em PNG na pasta Capturas de Tela do Windows, além da cópia para a área de transferência. Pelo menu da bandeja, quero poder salvar outra cópia no destino que eu escolher.
21. Como usuário, quero poder iniciar os dois tipos de captura pelo menu, para usá-los sem teclado e sem capturar o próprio menu.
22. Como usuário, quero receber orientação quando houver conflito de atalho ou falha de captura, para corrigir o problema sem receber uma imagem de outra janela.
23. Como usuário, quero manter os demais atalhos do Windows, inclusive Win + Shift + S, para continuar usando as ferramentas do sistema.
24. Como usuário, quero que o aplicativo aguarde sem capturar continuamente o desktop, para reduzir o consumo em repouso.
25. Como usuário, quero encerrar pelo menu e liberar imediatamente os atalhos, para voltar ao comportamento configurado no Windows.
26. Após salvar e copiar uma janela ou região, quero ver uma prévia com as dimensões no canto inferior direito, sem mudar o foco. Posso clicar para abrir o PNG ou fechar no ×. A prévia desaparece após quatro segundos ou antes da próxima captura.
27. Quero poder marcar ou desmarcar “Iniciar com o Windows” na bandeja. A opção começa desativada e, quando marcada, abre o Phoenix Print na bandeja ao entrar na minha conta.

## Implementation Decisions

### Contrato de produto

- Um executável Rust residente na bandeja. O único elemento visual durante a seleção é a sobreposição temporária. Sem janela principal, console, botão na barra de tarefas ou entrada permanente no Alt + Tab. Operação normal sem elevação.
- Aceitar uma operação de captura por vez. Repetições e novos pedidos durante uma captura não enfileiram ações nem disparam a ferramenta nativa. Sucesso, cancelamento e erro encerram a operação e devolvem o aplicativo ao repouso.
- Print Screen congela o desktop virtual antes de mostrar a sobreposição. Uma seleção com largura ou altura zero equivale a cancelar. Ao soltar uma seleção válida, remover a sobreposição e recortar o quadro congelado, não uma nova leitura da tela.
- Alt + Print Screen fixa a identidade da janela em primeiro plano ao receber o comando. Pelo menu, usar a janela ativa imediatamente antes da abertura do menu. Não redirecionar a captura se o foco mudar. Se a janela desaparecer, o quadro não chegar no prazo ou a captura for recusada, informar a falha sem capturar o desktop no lugar dela.
- Entregar a área visível inteira da janela em resolução nativa. Não aparar linhas ou colunas com base no conteúdo dos pixels. Não adicionar margem para acomodar sombras. O canal alfa representa a silhueta, não uma alteração da largura ou altura.

### Estratégia técnica proposta para a primeira versão

- Alvo inicial: Windows 11 x64. Usar as APIs nativas via windows-rs, com loop de mensagens Win32, ícone de notificação, instância única e recuperação após reinício do Explorer. O menu oferece Capturar região, Capturar janela, Salvar última captura, Iniciar com o Windows e Sair. Desabilitar salvar até haver uma imagem válida.
- Registrar os dois atalhos globais sem repetição. Validar o comportamento com outro aplicativo em primeiro plano, não apenas o retorno de RegisterHotKey. Se necessário, usar interceptação seletiva de teclado em thread dedicada, apenas para encaminhar os dois comandos e suprimir seus eventos correspondentes. Não armazenar digitação nem processar imagens nessa rotina. Não alterar preferências globais silenciosamente. Se o conflito persistir, identificar o atalho indisponível e orientar a liberação no Windows, mantendo o menu funcional.
- Para a região, começar com uma leitura pontual do desktop por BitBlt e sobreposição nativa com Direct2D. Usar coordenadas físicas com DPI por monitor, origens negativas e limites direito e inferior exclusivos. Se a topologia mudar durante a seleção, cancelar em vez de publicar um recorte desalinhado.
- Para a janela, usar Windows Graphics Capture direcionado ao HWND por CreateForWindow, com Direct3D 11 e captura de cursor desativada. Conferir o tamanho útil do quadro contra os limites visíveis do DWM (DWMWA_EXTENDED_FRAME_BOUNDS). Não confundir a borda invisível de redimensionamento com a moldura. Descartar quadros inconsistentes durante redimensionamento; limitar a espera e liberar a sessão ao terminar.
- Preservar o alfa útil da superfície. Quando faltar o recorte dos cantos, usar a região explícita da janela ou uma máscara suavizada baseada na geometria efetiva, estado, preferência do DWM e DPI. A preferência isolada não comprova o formato. Não aplicar raio fixo a todas as janelas, nem aplicar duas vezes a suavização. Não remover cores por semelhança com preto, branco ou fundo. Se não for possível isolar a janela com confiança, comunicar a limitação em vez de publicar um recorte contaminado.
- Converter a superfície para PNG RGBA com alfa não pré-multiplicado, respeitando o formato de origem e a distância entre linhas. Preparar PNG e CF_DIBV5 para a área de transferência antes de substituir o conteúdo anterior. Salvar o mesmo PNG na pasta Capturas de Tela configurada no Windows, sem sobrescrever arquivos. Cancelamento, falha de aquisição ou codificação não geram arquivos nem apagam a captura anterior. Informar falhas de gravação ou cópia sem impedir a outra saída. Manter a última captura em memória para salvamento explícito.
- Inicializar antecipadamente os recursos essenciais, aguardar eventos sem sondagem contínua e manter a codificação fora da interface. Reutilizar recursos gráficos enquanto isso beneficiar a latência sem reter quadros desnecessários.

## Testing Decisions

O usuário escolheu dois níveis: aplicativo completo no Windows e processamento isolado de imagem. O projeto ainda não possui testes de aplicação para reutilizar. Verificar resultados observáveis, não chamadas específicas de API, ordem de funções internas ou estrutura de arquivos.

### Aplicativo completo em sessão gráfica do Windows 11

- Acionar os atalhos reais com outro aplicativo em foco e verificar sobreposição, região resultante, formatos publicados e PNG salvo. Exercitar o Print Screen do Windows habilitado e desabilitado, conflito com outro registrador, tecla mantida, Win + Shift + S e liberação ao sair. Duas ferramentas acionadas para a mesma tecla constituem falha.
- Verificar instância única, ausência de janelas permanentes, menu, foco anterior ao menu, reinício do Explorer e recuperação após erro. Testar mudança de foco, fechamento da janela e indisponibilidade de captura. Preparar conteúdo conhecido na área de transferência e verificar sua preservação em cancelamentos e falhas anteriores à publicação.
- Selecionar um padrão de pixels conhecido nas quatro direções, incluindo 1 × 1 px, área vazia, Esc, monitor à esquerda da origem, seleção atravessando monitores e alteração da configuração de telas. Confirmar que o recorte corresponde ao instante congelado e não contém a sobreposição.
- Exercitar Bloco de Notas, Explorador, Terminal, navegador Chromium, VS Code, Calculadora e janela controlada com forma e conteúdo conhecidos. Cobrir escalas de 100%, 125%, 150% e 200%, janelas restauradas, encaixadas, maximizadas, retangulares e com cantos personalizados.
- Repetir a captura de uma janela estática de conteúdo opaco sobre fundos vermelho e verde. Decodificar os PNGs: mesmas dimensões físicas, alfa zero fora da silhueta, borda suavizada independente do fundo e preto interno intacto. Compor sobre branco e preto para detectar halos. Verificar separadamente uma janela com alfa nativo e outra parcialmente coberta por elemento externo que não roube foco.
- Conferir a colagem em consumidor compatível com alfa e a leitura de CF_DIBV5. Tratar o PNG decodificado como referência, pois o consumidor pode descartar transparência.

### Processamento isolado, sem desktop

- Fornecer imagens conhecidas, geometria física, escalas e pontos de seleção à operação de recorte e exportação. Comparar dimensões e pixels do PNG decodificado com o resultado esperado, sem depender da estratégia de compressão.
- Incluir origens negativas, limites exclusivos, linhas com preenchimento, canais vermelho e azul distintos, transparência total, parcial e opacidade completa, preto opaco, raios diferentes por escala, cantos retos e cantos já suavizados. Verificar que o tratamento não reduz dimensões nem escurece a borda por dupla aplicação do alfa.

### Metas de desempenho propostas

Medir em build release no Windows 11 x64, inicialmente em um monitor Full HD. Registrar hardware, conteúdo, dimensões e número de amostras. Medir o primeiro acionamento após ficar pronto e os acionamentos seguintes. Usar percentil 95 nas latências; não incluir o tempo que o usuário leva para arrastar.

| Intervalo ou recurso | Meta inicial |
| --- | ---: |
| Início do processo até bandeja e atalhos prontos | ≤ 300 ms |
| Print Screen até seleção visível e interativa | ≤ 50 ms |
| Soltar seleção até imagem disponível para colar | ≤ 150 ms |
| Alt + Print Screen até imagem disponível para colar | ≤ 250 ms |
| CPU média em repouso | ≤ 0,1% |
| Memória privada em repouso | ≤ 30 MB |

Priorizar a latência até a seleção interativa. Medir separadamente 4K e múltiplos monitores. Distinguir memória gráfica da privada e verificar se memória e handles se estabilizam após capturas consecutivas. As metas não são resultados já medidos.

## Out of Scope

Editor, anotações, gravação, OCR, histórico, upload, captura com rolagem, painel complexo de configurações, atualizador, outras plataformas e contorno de proteções de captura. Não substituir Win + Shift + S.

## Further Notes

Validar primeiro os dois riscos que podem alterar a implementação: exclusividade dos atalhos com a Ferramenta de Captura habilitada e fidelidade do alfa em janelas reais. Depois integrar bandeja, saída de imagem, seleção, captura de janela e medições. O Windows não garante que toda moldura personalizada exponha sua geometria exata. Registrar incompatibilidades observadas sem tratar a preferência de arredondamento como garantia nem reduzir silenciosamente os critérios de qualidade.

Referências: [atalhos globais](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey), [captura por janela](https://learn.microsoft.com/en-us/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createforwindow), [limites visíveis](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowrect) e [geometria dos cantos no Windows 11](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-rounded-corners).
