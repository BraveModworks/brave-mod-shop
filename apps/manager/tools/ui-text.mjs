import { parse } from 'svelte/compiler';

const displayedAttributes = new Set([
  'alt', 'aria-label', 'aria-description', 'aria-valuetext', 'placeholder',
  'title', 'label', 'hint', 'description', 'message', 'note'
]);

// Inspect output branches, not identifiers, comparison operands or translation
// keys. Mod-supplied values, IDs and expressions that read data are not copy.
function outputText(node, emit) {
  if (!node) return;
  switch (node.type) {
    case 'Text': emit(node.data); break;
    case 'ExpressionTag': outputText(node.expression, emit); break;
    case 'Literal': if (typeof node.value === 'string') emit(node.value); break;
    case 'TemplateLiteral':
      for (const quasi of node.quasis) emit(quasi.value.cooked ?? quasi.value.raw);
      for (const expression of node.expressions) outputText(expression, emit);
      break;
    case 'ConditionalExpression':
      outputText(node.consequent, emit);
      outputText(node.alternate, emit);
      break;
    case 'LogicalExpression':
      if (node.operator !== '&&') outputText(node.left, emit);
      outputText(node.right, emit);
      break;
    case 'BinaryExpression':
      if (node.operator === '+') {
        outputText(node.left, emit);
        outputText(node.right, emit);
      }
      break;
  }
}

export function uiText(source) {
  const { fragment } = parse(source, { modern: true });
  const found = [];
  function record(kind, value) {
    const normalized = value.replace(/\s+/g, ' ').trim();
    if (/\p{L}/u.test(normalized)) found.push([kind, normalized]);
  }
  function walk(node) {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) {
      for (const child of node) walk(child);
      return;
    }
    if (node.type === 'Text' || node.type === 'ExpressionTag') {
      outputText(node, value => record('text', value));
      return;
    }
    if (node.type === 'Attribute') {
      if (displayedAttributes.has(node.name) && node.value !== true) {
        for (const part of Array.isArray(node.value) ? node.value : [node.value]) {
          outputText(part, value => record(node.name, value));
        }
      }
      return;
    }
    // Follow Svelte template fragments (including blocks and snippets), not
    // JavaScript expressions, event handlers, directives or CSS.
    for (const key of ['nodes', 'fragment', 'attributes', 'body', 'consequent',
      'alternate', 'fallback', 'pending', 'then', 'catch']) {
      walk(node[key]);
    }
  }
  walk(fragment);
  return found;
}
