import { afterEach, describe, expect, it } from 'vitest';
import { markdownHtml, inlineMarkdown, repairMarkdown, createMarkdown } from '../../../crates/server/assets/core/markdown.js';
import { texToMathml, inlineMathAt, blockMathAt } from '../../../crates/server/assets/core/math.js';
import { parseFlowchart, mermaidSvg } from '../../../crates/server/assets/core/diagram.js';
import markdownCss from '../../../crates/server/assets/core/markdown.css?inline';
import { pillify } from '../../../crates/server/assets/core/mentions.js';

afterEach(() => { document.body.innerHTML = ''; });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };
const MATHML = 'http://www.w3.org/1998/Math/MathML';

describe('formulas (core/math.js)', () => {
  it('$…$ in a sentence becomes an inline MathML formula with powers', () => {
    const el = mount(markdownHtml('Mathe im Satz: $a^2+b^2=c^2$, fertig.'));
    const math = el.querySelector('p > math');
    expect(math).not.toBeNull();
    expect(math.namespaceURI).toBe(MATHML);
    expect(math.getAttribute('display')).toBeNull();
    expect(math.querySelectorAll('msup').length).toBe(3);
    expect(math.querySelector('annotation').textContent).toBe('a^2+b^2=c^2');
    expect(el.querySelector('p').textContent).toContain('fertig.');
    expect(el.querySelector('p').textContent).not.toContain('$');
  });

  it('$$…$$ on its own line is a block formula; \\text, the decimal comma and the minus sign render as in TeX', () => {
    const el = mount(markdownHtml('Als eigener Block:\n$$\\text{Rest} = 123{,}45\\,€ - \\text{Retoure}$$\n\nDanach Text.'));
    const block = el.querySelector('.markdown__math-block > math[display="block"]');
    expect(block).not.toBeNull();
    expect([...block.querySelectorAll('mtext')].map(node => node.textContent)).toEqual(['Rest', 'Retoure']);
    expect(block.querySelector('mn').textContent).toBe('123,45');
    expect([...block.querySelectorAll('mo')].map(node => node.textContent)).toContain('−');
    expect(el.querySelector('p').textContent).toBe('Als eigener Block:');
    expect(el.querySelectorAll('.markdown__block').length).toBe(3);
  });

  it('a block formula over several lines and \\[ … \\] work; an unclosed $$ stays text', () => {
    expect(blockMathAt(['$$', 'x = 1', '$$'], 0)).toEqual({ tex: '\nx = 1\n', end: 3 });
    expect(blockMathAt(['\\[ x \\]'], 0)).toEqual({ tex: ' x ', end: 1 });
    expect(blockMathAt(['$$', 'x = 1'], 0)).toBeNull();
    const el = mount(markdownHtml('$$\n\\frac{a}{b}\n$$'));
    expect(el.querySelector('math[display="block"] mfrac')).not.toBeNull();
    expect(mount(markdownHtml('$$ x = 1')).querySelector('math')).toBeNull();
  });

  it('fractions, roots, Greek letters, indices and operators', () => {
    const el = mount(`<div>${texToMathml('\\frac{1}{2} + \\sqrt{x^2+1} + \\sqrt[3]{8} \\leq \\alpha_1 \\cdot \\Omega \\pm \\infty')}</div>`);
    expect(el.querySelector('mfrac').children.length).toBe(2);
    expect(el.querySelector('msqrt msup')).not.toBeNull();
    expect(el.querySelector('mroot').lastElementChild.textContent).toBe('3');
    expect(el.querySelector('msub').textContent).toBe('α1');
    const text = el.querySelector('math semantics').firstElementChild.textContent;
    for (const symbol of ['≤', '⋅', 'Ω', '±', '∞']) expect(text).toContain(symbol);
  });

  it('a power after \\left( … \\right) belongs to the whole bracket, so both brackets grow with a fraction (pq formula)', () => {
    const el = mount(`<div>${texToMathml('\\sqrt{\\left(\\frac{5}{2}\\right)^2-6}', true)}</div>`);
    const base = el.querySelector('msqrt msup').firstElementChild;
    expect(base.localName).toBe('mrow');
    expect(base.querySelector('mfrac')).not.toBeNull();
    expect([...base.children].filter(node => node.localName === 'mo').map(node => node.textContent)).toEqual(['(', ')']);
    // Open to one side, nested and never closed stay readable.
    expect(mount(`<div>${texToMathml('\\left. x \\right|_0^1')}</div>`).querySelector('msubsup > mrow').textContent).toBe('x|');
    expect(mount(`<div>${texToMathml('\\left[ \\left( a \\right)^2 + b \\right]_n')}</div>`).querySelector('msub > mrow msup > mrow').textContent).toBe('(a)');
    expect(mount(`<div>${texToMathml('\\left( x + 1')}</div>`).querySelector('math semantics').firstElementChild.textContent).toBe('(x+1');
  });

  it('the stylesheet names a font with math measurements, so brackets are drawn as high as the fraction in every browser', () => {
    const style = document.createElement('style');
    style.textContent = markdownCss;
    document.body.innerHTML = `<div>${texToMathml('\\left(\\frac{5}{2}\\right)^2', true)}</div>`;
    document.body.append(style);
    const first = getComputedStyle(document.querySelector('math')).fontFamily.split(',')[0];
    expect(first).toContain('STIX Two Math');
    // The font ships with macOS; other systems only check its name.
    if (!/Mac/.test(navigator.platform)) return;
    const fraction = document.querySelector('mfrac').getBoundingClientRect().height;
    for (const bracket of document.querySelectorAll('mo[stretchy="true"]')) expect(bracket.getBoundingClientRect().height).toBeGreaterThan(fraction * 0.9);
  });

  it('sums with limits under and over in a block, beside in a sentence; \\left( \\right) and \\mathbb', () => {
    expect(mount(`<div>${texToMathml('\\sum_{i=1}^{n} i', true)}</div>`).querySelector('munderover')).not.toBeNull();
    expect(mount(`<div>${texToMathml('\\sum_{i=1}^{n} i')}</div>`).querySelector('msubsup')).not.toBeNull();
    const el = mount(`<div>${texToMathml('\\left( x \\right) \\in \\mathbb{R}')}</div>`);
    expect(el.querySelector('mo[stretchy="true"]').textContent).toBe('(');
    expect(el.textContent).toContain('ℝ');
  });

  it('reads a division with a colon and other math signs between numbers as a formula', () => {
    for (const text of ['Dein Schnitt ist **2,4** ($12 : 5$).', 'Das sind $3 · 4$ Kisten', 'also $13 ÷ 6$ Stück', 'etwa $2 ≈ 2,1$ hier']) expect(inlineMarkdown(text), text).toContain('<math');
    for (const text of ['Preise: $10 und 20$ mehr', 'Eintritt $5 : ab 20$ frei']) expect(inlineMarkdown(text), text).not.toContain('<math');
  });

  it('prices and shell variables are not formulas', () => {
    for (const text of [
      'Das kostet 5 $ und 10 $.', 'Zwischen $5 und $10.', 'von $5 bis $10', '$5-$10', 'US$5 oder US$6', 'echo $HOME/$PATH', 'nur ein $ Zeichen',
      // The "$" after the amount: a "$" right after a digit or letter never opens a formula.
      'Abo 10$/Monat, Jahresabo 100$.', 'Preis 5$, das andere 7$', 'zwischen 5$-10$', 'für 3$/kg und 5$/kg',
      // A shell variable "${NAME}" is not a formula either.
      // biome-ignore lint/suspicious/noTemplateCurlyInString: the literal "${…}" of a shell variable is the case under test
      'Shell: ${HOME}/${USER}',
      // Two amounts with words between them: a formula that starts with a number and has spaces needs a math sign.
      '$10 or 20$ later', 'kostet $5 pro Stück, also 15$ für drei',
    ]) {
      const el = mount(`<p>${inlineMarkdown(text)}</p>`);
      expect(el.querySelector('math'), text).toBeNull();
      expect(el.textContent, text).toBe(text);
    }
    // Real formulas next to these rules still render: a number alone, a sum with signs, a closing "$" after a digit, TeX with "${".
    // biome-ignore lint/suspicious/noTemplateCurlyInString: TeX "${}^{14}C" is the case under test
    for (const [text, tex] of [['Teile durch $3$.', '3'], ['Es gilt $2 + 3 = 5$.', '2 + 3 = 5'], ['Also $x = 10$ hier', 'x = 10'], ['Isotop ${}^{14}C$ hier', '{}^{14}C'], ['Fläche $2 \\cdot 3$', '2 \\cdot 3']]) {
      const el = mount(`<p>${inlineMarkdown(text)}</p>`);
      expect(el.querySelector('math annotation')?.textContent, text).toBe(tex);
    }
    expect(inlineMathAt('$a$', 0)).toEqual({ tex: 'a', length: 3 });
    expect(inlineMathAt('$a\n$', 0)).toBeNull();
  });

  it('Chinese and Japanese text without spaces around a formula, and TeX that starts with a braced group, still render', () => {
    // biome-ignore lint/suspicious/noTemplateCurlyInString: TeX "${x}^2" is the case under test
    for (const [text, tex] of [['公式$a^2$。', 'a^2'], ['式は$x+1$です', 'x+1'], ['Es gilt ${x}^2$ hier', '{x}^2'], ['Ist es ${x}^2$?', '{x}^2'], ['Also ${x}^2$!', '{x}^2'], ['Mit ${x}_1$, dann', '{x}_1'], ['Fett **${x}^2$** hier', '{x}^2'], ['Kursiv *${x}^2$* hier', '{x}^2'], ['Zitat "${x}^2$" hier', '{x}^2'], ["Zitat '${x}^2$' hier", '{x}^2'], ['Ψ $\\psi$ und ψ$', '\\psi']]) {
      const el = mount(`<p>${inlineMarkdown(text)}</p>`);
      expect(el.querySelector('math annotation')?.textContent, text).toBe(tex);
    }
    // A Greek or Cyrillic letter right before the "$" is a word like a Latin one: a price, not a formula.
    // biome-ignore lint/suspicious/noTemplateCurlyInString: the shell variables are the case under test
    for (const text of ['Цена 5$ и 7$', 'echo ${A}$B', 'cp ${SRC}/a ${DST}/b$', 'cp ${SRC}_old/$(date)', 'mv ${A}_x/${B}', 'echo ${A}_$?', 'cp ${SRC}_old/$@', 'x ${A}_b/$[1+2]', "echo ${PRE}_$'x'", 'ls ${D}_$#', 'echo ${A}_$*']) {
      expect(mount(`<p>${inlineMarkdown(text)}</p>`).querySelector('math'), text).toBeNull();
    }
  });

  it('\\$ is a literal dollar, and _ or * inside a formula is not emphasis', () => {
    expect(mount(`<p>${inlineMarkdown('\\$x$ kostet')}</p>`).textContent).toBe('$x$ kostet');
    const el = mount(`<p>${inlineMarkdown('Index $a_1$ und $b_2$ und $x*y$')}</p>`);
    expect(el.querySelectorAll('math').length).toBe(3);
    expect(el.querySelector('em')).toBeNull();
  });

  it('\\( … \\) is an inline formula; a lone \\( stays an escaped bracket', () => {
    expect(mount(`<p>${inlineMarkdown('Also \\(x^2\\) hier')}</p>`).querySelector('math msup')).not.toBeNull();
    expect(mount(`<p>${inlineMarkdown('Klammer \\( offen')}</p>`).textContent).toBe('Klammer ( offen');
  });

  it('formula text is escaped, unknown commands stay readable and nothing has a style attribute', () => {
    const el = mount(`<div>${texToMathml('\\foo{x} < <img src=x onerror=alert(1)> \\text{<b>}')}</div>`);
    expect(el.querySelector('img, b')).toBeNull();
    expect(el.textContent).toContain('\\foo');
    expect(el.querySelector('[style]')).toBeNull();
  });

  it('repairing a streamed answer leaves a * inside a formula alone', () => {
    expect(repairMarkdown('Es gilt $a*b$')).toBe('Es gilt $a*b$');
    expect(repairMarkdown('Das ist *wichtig')).toBe('Das ist *wichtig*');
  });

  it('repairing a streamed answer treats prices like the renderer does: emphasis between two amounts is closed', () => {
    expect(repairMarkdown('Preis 5$, **das andere 7$')).toBe('Preis 5$, **das andere 7$**');
    expect(repairMarkdown('Abo 10$/Monat, *Jahresabo 100$')).toBe('Abo 10$/Monat, *Jahresabo 100$*');
    expect(repairMarkdown('Es gilt $a*b$ und **fett')).toBe('Es gilt $a*b$ und **fett**');
    // A closed block formula over several lines in the last paragraph: its "__" and "*" are not markdown either.
    expect(repairMarkdown('Text\n$$\na__b * c\n$$')).toBe('Text\n$$\na__b * c\n$$');
  });

  it('the streaming caret after a formula at the end of a list item is an HTML element, not inside the MathML', () => {
    const answer = createMarkdown({ streaming: true, text: '- Punkt $x^2$' });
    document.body.append(answer.el);
    const caret = answer.el.querySelector('[data-slot="markdown-caret"]');
    expect(caret).not.toBeNull();
    expect(caret.namespaceURI).toBe('http://www.w3.org/1999/xhtml');
    expect(caret.closest('math')).toBeNull();
    expect(caret.parentElement.tagName).toBe('LI');
  });

  it('the streaming caret ends a list item even when it ends with bold text', () => {
    const answer = createMarkdown({ streaming: true, text: '- **fett** und weiter' });
    document.body.append(answer.el);
    const caret = answer.el.querySelector('[data-slot="markdown-caret"]');
    expect(caret.parentElement.tagName).toBe('LI');
    expect(caret.previousSibling.textContent).toBe(' und weiter');
  });

  it('math: false keeps the dollar signs as text', () => {
    expect(mount(`<p>${inlineMarkdown('$a$', { math: false })}</p>`).textContent).toBe('$a$');
  });
});

describe('flowcharts (core/diagram.js)', () => {
  const TEAM = 'flowchart LR\n  U[Du] --> R[Romy]\n  R --> S[Schule]\n  R --> F[Finanzen]\n  R --> C[Coding]';

  it('parses nodes, labels, shapes, chains, & groups and edge kinds', () => {
    const chart = parseFlowchart('graph TD\n  A([Start]) --> B{Frage?}\n  B -->|ja| C((Ende)) --> D\n  B -- nein --> E["Mit, Komma"]\n  E -.-> F & G\n  F ==> G\n  A --- G\n  %% Kommentar\n  classDef x fill:#f00\n  style A fill:#f00');
    expect(chart.direction).toBe('TD');
    expect(chart.nodes.map(node => [node.id, node.text, node.shape])).toEqual([
      ['A', 'Start', 'stadium'], ['B', 'Frage?', 'diamond'], ['C', 'Ende', 'circle'], ['D', 'D', 'rect'], ['E', 'Mit, Komma', 'rect'], ['F', 'F', 'rect'], ['G', 'G', 'rect'],
    ]);
    const edges = chart.edges.map(edge => `${edge.from}${edge.arrow === 'none' ? '-' : '>'}${edge.to}:${edge.text}:${edge.line}`);
    expect(edges).toEqual(['A>B::solid', 'B>C:ja:solid', 'C>D::solid', 'B>E:nein:solid', 'E>F::dotted', 'E>G::dotted', 'F>G::thick', 'A-G::solid']);
  });

  it('quoted labels keep brackets, trapezoids keep their node, and a chart the parser cannot read fully stays a code block', () => {
    const quoted = parseFlowchart('graph LR\nA["Liste [1]"] --> B');
    expect(quoted.nodes.map(node => [node.id, node.text])).toEqual([['A', 'Liste [1]'], ['B', 'B']]);
    expect(quoted.edges.map(edge => `${edge.from}>${edge.to}`)).toEqual(['A>B']);
    const shapes = parseFlowchart('graph LR\nA[/x\\] --> B[\\y/] --> C[/z/]');
    expect(shapes.nodes.map(node => [node.id, node.text])).toEqual([['A', 'x'], ['B', 'y'], ['C', 'z']]);
    expect(shapes.edges.length).toBe(2);
    expect(parseFlowchart('graph LR\nA["Start (jetzt)"] --> B').nodes[0].text).toBe('Start (jetzt)');
    // Mermaid itself rejects these; drawing half of them would hide the source, so they stay code.
    for (const source of ['graph LR\nA(Start (jetzt)) --> B', 'graph LR\nA[Liste [1]] --> B', 'graph LR\nA --> B ??? C', 'graph LR\nA --> B\n--> C']) {
      expect(parseFlowchart(source), source).toBeNull();
      const el = mount(markdownHtml(`\`\`\`mermaid\n${source}\n\`\`\``));
      expect(el.querySelector('.markdown__diagram'), source).toBeNull();
      expect(el.querySelector('.code-block'), source).not.toBeNull();
    }
  });

  it('"A --text--> C" without spaces around the label is a labelled edge', () => {
    const chart = parseFlowchart('graph LR\nA --text--> C\nC --x D');
    expect(chart.edges.map(edge => `${edge.from}>${edge.to}:${edge.text}`)).toEqual(['A>C:text', 'C>D:']);
  });

  it('"A --oB" is a circle edge to B, "A --xB" a cross edge; "A --oben--> B" stays a label', () => {
    expect(parseFlowchart('graph LR\nA --oB\nB --xC\nC ==oD').edges.map(edge => `${edge.from}>${edge.to}:${edge.text}`)).toEqual(['A>B:', 'B>C:', 'C>D:']);
    expect(parseFlowchart('graph LR\nA --oben--> B').edges.map(edge => `${edge.from}>${edge.to}:${edge.text}`)).toEqual(['A>B:oben']);
  });

  it('a ";" inside a label or of an entity does not split the statement; one between statements does', () => {
    const entity = parseFlowchart('graph LR\nA["say #quot;hi#quot; #amp; go"] --> B');
    expect(entity.nodes.map(node => [node.id, node.text])).toEqual([['A', 'say "hi" & go'], ['B', 'B']]);
    expect(parseFlowchart('graph LR\nA["a; b"] --> B').nodes[0].text).toBe('a; b');
    expect(parseFlowchart('graph LR\nA[Schritt 1; dann 2] --> B').nodes[0].text).toBe('Schritt 1; dann 2');
    expect(parseFlowchart('graph LR\nA -->|x; y| B').edges[0].text).toBe('x; y');
    const two = parseFlowchart('graph LR\nA --> B; B --> C;\nstyle A fill:#123; C --> D');
    expect(two.edges.map(edge => `${edge.from}>${edge.to}`)).toEqual(['A>B', 'B>C', 'C>D']);
    // A colour after ": " is no entity, and a style statement never holds one: the ";" after it still ends the statement.
    const styled = parseFlowchart('graph LR\nA --> B;\nclassDef x fill:#123, color: #456; B --> C\nstyle C stroke: #333; C --> D');
    expect(styled.edges.map(edge => `${edge.from}>${edge.to}`)).toEqual(['A>B', 'B>C', 'C>D']);
    // An entity in the text of an edge still keeps its ";".
    expect(parseFlowchart('graph LR\nA -- say #quot;hi#quot; --> B').edges.map(edge => `${edge.from}>${edge.to}`)).toEqual(['A>B']);
    // A "|" inside a [bracket] label is no edge label: the ";" after the edge still splits.
    const bar = parseFlowchart('graph LR\nA[a|b] --> B; B --> C');
    expect(bar?.nodes[0].text).toBe('a|b');
    expect(bar?.edges.map(edge => `${edge.from}>${edge.to}`)).toEqual(['A>B', 'B>C']);
  });

  it('an entity in a comment, a title, a description or a subgraph name keeps its ";"; so does a colon in edge text', () => {
    // These lines are skipped whole: the text after the entity is no statement of its own (no chart lost, no extra node).
    for (const line of ['accTitle: Say #quot;hi#quot; here', 'accDescr: a #amp; b', '%% note #quot;x#quot;', '%% a; b']) {
      const chart = parseFlowchart(`graph LR\n${line}\nA --> B`);
      expect(chart?.nodes.map(node => node.id), line).toEqual(['A', 'B']);
    }
    const sub = parseFlowchart('graph LR\nsubgraph One #35;1\nA --> B\nend');
    expect(sub?.nodes.map(node => node.id)).toEqual(['A', 'B']);
    // A colon in the text of an edge is no colour: the entity after it is still text.
    const ratio = parseFlowchart('graph LR\nA -- ratio: #35;1 --> B');
    expect(ratio?.edges.map(edge => `${edge.from}>${edge.to}`)).toEqual(['A>B']);
  });

  it('an accDescr block over several lines is skipped, like the one-line form', () => {
    const chart = parseFlowchart('flowchart LR\naccTitle: Titel\naccDescr {\n  Eine längere\n  Beschreibung\n}\naccDescr: kurz\nA --> B');
    expect(chart.nodes.map(node => node.id)).toEqual(['A', 'B']);
    expect(chart.edges.length).toBe(1);
  });

  it('"A-->B" without spaces is two nodes', () => {
    expect(parseFlowchart('graph LR\nA-->B').nodes.map(node => node.id)).toEqual(['A', 'B']);
  });

  it('a ```mermaid flowchart is drawn as an SVG with boxes and curved arrows, left to right', () => {
    const el = mount(markdownHtml(`Ein Diagramm:\n\n\`\`\`mermaid\n${TEAM}\n\`\`\``));
    const svg = el.querySelector('.markdown__diagram > svg.markdown__diagram-svg');
    expect(svg).not.toBeNull();
    expect(el.querySelector('.code-block')).toBeNull();
    expect(svg.getAttribute('role')).toBe('img');
    expect(svg.getAttribute('aria-label')).toContain('Romy');
    expect([...svg.querySelectorAll('.markdown__diagram-text')].map(text => text.textContent)).toEqual(['Du', 'Romy', 'Schule', 'Finanzen', 'Coding']);
    expect(svg.querySelectorAll('path.markdown__diagram-edge').length).toBe(4);
    expect(svg.querySelectorAll('.markdown__diagram-head').length).toBe(4);
    for (const edge of svg.querySelectorAll('path.markdown__diagram-edge')) expect(edge.getAttribute('d')).toMatch(/^M[\d. ]+C/);
    expect(svg.querySelector('[style]')).toBeNull();
    // Ranks run left to right; the three children share one column and start at one line.
    const boxes = [...svg.querySelectorAll('rect.markdown__diagram-node')].map(rect => ({ x: Number(rect.getAttribute('x')), y: Number(rect.getAttribute('y')) }));
    expect(boxes[0].x).toBeLessThan(boxes[1].x);
    expect(boxes[1].x).toBeLessThan(boxes[2].x);
    expect(new Set(boxes.slice(2).map(box => box.x)).size).toBe(1);
    expect(new Set(boxes.slice(2).map(box => box.y)).size).toBe(3);
  });

  it('top down puts the ranks in rows; a cycle does not loop forever', () => {
    const svg = mount(`<div>${mermaidSvg('graph TD\nA --> B\nB --> C\nC --> A')}</div>`).firstElementChild;
    const ys = [...svg.querySelectorAll('rect')].map(rect => Number(rect.getAttribute('y')));
    expect(ys[0]).toBeLessThan(ys[1]);
    expect(ys[1]).toBeLessThan(ys[2]);
    expect(svg.querySelectorAll('path.markdown__diagram-edge').length).toBe(3);
  });

  it('edge labels are drawn, and labels are escaped', () => {
    const svg = mount(`<div>${mermaidSvg('graph LR\nA["<img src=x>"] -->|<b>ja</b>| B')}</div>`).firstElementChild;
    expect(svg.querySelector('img, b')).toBeNull();
    expect(svg.querySelector('.markdown__diagram-label').textContent).toBe('<b>ja</b>');
  });

  it('other Mermaid kinds, broken charts and an unclosed fence stay a code block', () => {
    for (const source of ['```mermaid\nsequenceDiagram\n  A->>B: Hallo\n```', '```mermaid\npie title X\n```', '```mermaid\ngraph LR\n```', `\`\`\`mermaid\n${TEAM}`]) {
      const el = mount(markdownHtml(source));
      expect(el.querySelector('.markdown__diagram'), source).toBeNull();
      expect(el.querySelector('.code-block'), source).not.toBeNull();
    }
    expect(mermaidSvg('flowchart LR\nA[offen --> B')).toBe('');
  });

  it('a streamed answer shows code until the fence closes, then the drawing', () => {
    const answer = createMarkdown({ streaming: true, text: `\`\`\`mermaid\n${TEAM}` });
    document.body.append(answer.el);
    expect(answer.el.querySelector('.code-block')).not.toBeNull();
    answer.setText(`\`\`\`mermaid\n${TEAM}\n\`\`\``);
    answer.setStreaming(false);
    expect(answer.el.querySelector('.markdown__diagram svg')).not.toBeNull();
    expect(answer.el.querySelector('.code-block')).toBeNull();
  });
});

describe('mentions next to formulas and diagrams (core/mentions.js)', () => {
  const bots = [{ name: 'Romy' }];
  const botPill = bot => `<span class="mention-pill">${bot.name}</span>`;

  it('an @Name in a diagram label stays text inside the SVG; every box stays in the drawing', () => {
    const html = pillify(markdownHtml('Das Team:\n\n```mermaid\nflowchart LR\n  U[Du] --> R[@Romy]\n  R --> S[Schule]\n  R --> F[Finanzen]\n```\n\nFrag @Romy.'), { bots, botPill });
    const el = mount(html);
    const svg = el.querySelector('.markdown__diagram > svg');
    expect(svg.querySelectorAll('.markdown__diagram-box').length).toBe(4);
    expect(el.querySelectorAll('.markdown__diagram-box').length).toBe(4);
    expect(svg.querySelector('.mention-pill')).toBeNull();
    expect([...svg.querySelectorAll('.markdown__diagram-text')].map(text => text.textContent)).toContain('@Romy');
    // Outside the drawing the mention is still a pill.
    expect(el.querySelector('p .mention-pill')?.textContent).toBe('Romy');
  });

  it('keeps the space at the edge of a text: MathML would drop it and "I: e" became "I:e"', () => {
    expect(texToMathml('\\text{I: } e')).toContain('<mtext>I:\u00a0</mtext>');
    expect(texToMathml('5 \\text{ kg}')).toContain('<mtext>\u00a0kg</mtext>');
  });

  it('an @Name in a formula stays inside the MathML', () => {
    const el = mount(pillify(markdownHtml('Rechnung $\\text{an @Romy}$ fertig'), { bots, botPill }));
    const math = el.querySelector('p > math');
    expect(math.querySelector('annotation').textContent).toBe('\\text{an @Romy}');
    expect(math.querySelector('mtext').textContent).toBe('an @Romy');
    expect(el.querySelector('.mention-pill')).toBeNull();
    expect(el.querySelector('p').lastChild.textContent).toBe(' fertig');
  });

  it('a sign that belongs to its number stands without gaps, a minus between two terms keeps them', () => {
    const signs = tex => (texToMathml(tex).match(/<mo[^>]*>[−±]<\/mo>/g) || []).map(mo => mo.includes('prefix'));
    expect(signs('b=-5')).toEqual([true]);
    expect(signs('2\\cdot -3 - 4')).toEqual([true, false]);
    expect(signs('(a) - 1 \\pm x')).toEqual([false, false]);
  });
});
