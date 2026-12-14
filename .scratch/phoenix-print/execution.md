# Execução — Phoenix Print

[Spec](spec.md) · main · base_sha: efe42b957eb38fea11d2cd612412cf167e5f4e7d

Checkout: C:/Workspace/Phoenix Print. Índice vazio; apenas a spec preexistente, não rastreada. Sem tickets anteriores. Rust 1.99 MSVC x64. Testes confirmados: aplicativo no Windows e recorte/exportação isolados. Um monitor disponível.

Ordem: 01 → 02 → 03 → validação integrada e revisão Standards/Spec.

01 implementado em b89f4b16ef. Três testes de imagem e Clippy sem avisos.
02 implementado em 952dfc5692. Teste Win32 interativo com Alt + Print Screen, instância única, PNG e DIBV5: duas capturas 466 × 293 sobre fundos distintos. Corrigido alfa residual medido em 15/255 e transferida a publicação para a thread dona da janela.
03 implementado em 59abe874e0. Inspeção visual da seleção 300 × 140 e teste de integração aprovados em 2560 × 1440.

## Validação integrada

- 6990997c28: medições e liberação do dispositivo entre sequências. 3dad81e3b2: correções da revisão. O driver manteve memória alocada após encerrar a sessão e houve crescimento de handles entre capturas. Agora o mesmo executável isola o WGC em um auxiliar transitório, sem segunda bandeja. A fila libera o auxiliar depois de 750 ms ociosa. A seleção usa GDI sobre o bitmap congelado, em vez de inicializar Direct2D. O registro de atalho tardio foi removido: se a interceptação seletiva falhar, orientar o usuário e manter o menu.
- 04c83931ca: novo limite de dois segundos para a transação com o auxiliar, inclusive leitura dos pixels. As mensagens apenas acordam a interface; a entrega dos comandos e resultados usa canais. Testes adicionais para cobertura nativa parcial e recorte de um pixel nas últimas linhas e colunas.
- 04e9de09ff: preservar também blocos de alfa parcial, não apenas um pixel isolado. A remoção de sombra residual é uma heurística limitada a franjas de baixa opacidade. Não há garantia universal para geometrias personalizadas.
- Windows 11 x64, Ryzen 9 7900X3D, Radeon integrada e RTX 4070 Ti SUPER, uma tela 2560 × 1440. Release, 20 acionamentos por fluxo: janela controlada de 466 × 293 px com centro preto, recorte de 300 × 140 px. Primeira janela: 230,3 ms. Primeira seleção: 30,4 ms. P95: 38,9 ms para janela, 30,8 ms até a sobreposição aceitar entrada, 13,5 ms da soltura até disponibilizar a imagem. Não extrapolar para outras resoluções ou conteúdos.
- Processo residente: 171 handles após 2 e 20 janelas; 193 em repouso após a série e após maximizar. Memória privada em repouso: 1.988 KiB no início, 2.224 KiB após a série, 17.824 KiB após maximizar. CPU sem incremento de ticks em amostras ociosas de 1 s. Medição do residente exclui o auxiliar durante a captura.
- Comandos: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo build --locked --release` e `PHOENIX_BENCH=1 cargo test --release --test windows --test image -- --include-ignored --nocapture` em Bash. O último exige desktop interativo, usa teclado e mouse, altera o clipboard e requer Phoenix Print fechado. Seis testes de imagem e uma integração passaram. A integração exercitou instância única, janelas normal, quadrada e maximizada, fundos vermelho/verde, PNG e CF_DIBV5, repetição, Esc, área vazia e canto extremo, quatro direções, 1 × 1 e aviso de mudança de resolução.
- Verificação manual: ícone, menu, seleção, ativação de Salvar última captura, abertura e cancelamento de Salvar como, saída com código 0. Não foi gravada imagem do desktop em disco.
- A medição inicial de abertura inclui a janela de teste; não é uma distribuição da latência de inicialização do aplicativo. Não foram validados 4K, monitores físicos com DPI misto, reinício real do Explorer, a matriz inteira de aplicativos, conflitos de atalho com configurações diferentes do sistema nem a gravação em disco. Não alterar preferências, encerrar processos de terceiros ou capturar conteúdo privado para completar a matriz.

## Revisão e continuidade

- Standards: a revisão independente confirmou a resolução dos problemas de triagem, extremidades e notificações da fila. Status é o rótulo de triagem; Execução representa progresso local. Os adaptadores compartilham a superfície emprestada e os comandos tipados. A leitura de PNG permanece em cada suíte porque uma recebe bytes do clipboard e a outra valida diretamente a exportação.
- Spec: corrigidos o foco tardio, concorrência, recuperação do ícone durante seleção, o limite da operação e a geometria. Mantido Esc temporário apenas durante a seleção, com cancelamento ao mudar o aplicativo ativo: a bandeja não consegue exigir foco no Windows. A última ressalva de alfa 128 foi coberta por regressão para bloco 2 × 2 e pelo teste com DWM real. Nenhum cenário de timeout de driver foi provocado.
- 01 concluído. 02 e 03 implementados, aguardando validação adicional da matriz acima antes do encerramento. Próxima etapa: homologar em ambiente com os monitores e aplicativos correspondentes. A spec original foi preservada.
