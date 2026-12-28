// Native elements are only render targets of the Base UI part that owns their behavior.
const native = new Set(['button', 'input', 'textarea', 'form', 'fieldset', 'details', 'summary', 'meter'])
const slots = new Map([
  ['@base-ui/react/input:Input', 'textarea'],
  ['@base-ui/react/switch:Switch.Root', 'button'],
  ['@base-ui/react/radio:Radio.Root', 'button'],
  ['@base-ui/react/combobox:Combobox.Item', 'button'],
])
const controls = 'Use Action, ToggleAction, TextInput, TextArea, EntryForm or FieldGroup from components/Primitives, or a shared choice, disclosure or progress control. Only a Base UI render slot can use its native target.'
const behavior = 'Use the shared renderer components. Import Base UI only in components/ and keep behavior there.'
const styles = 'Use a CSS class with theme tokens in the renderer.'
const edges = 'What scrolls under a header fades through PageFrame, ListFrame or ScrollPage (components/PageFrame.tsx), which place the edges themselves: use one of them instead of the scroll-edge classes (docs/guides/desktop-styles.md#pages).'
const edge = /(?:^|\s)scroll-edges?(?:\s|$)/
const base = /^@(base-ui|floating-ui)\//

export const rendererControls = {
  meta: { type: 'problem', schema: [] },
  create(context) {
    const filename = context.filename.replaceAll('\\', '/')
    const shared = filename.includes('/renderer/components/')
    const frame = filename.endsWith('/renderer/components/PageFrame.tsx')
    const factories = new Set(['createElement'])
    const imports = new Map()
    const report = (node, message) => context.report({ node, message })
    function checkRole(node, role) {
      // ComposerMenu's list is driven by an IME-aware contenteditable, which must keep focus.
      if (/^(option|listbox)$/.test(role) && !filename.endsWith('/views/chat/ComposerMenu.tsx')) report(node, controls)
      if (/^(menu|menuitem|progressbar|button|switch|radio|radiogroup|toolbar|tab|tablist|tooltip|checkbox|slider|combobox)$/.test(role)) report(node, controls)
    }
    function allowedSlot(node) {
      const attribute = node.parent.parent.parent
      if (!shared || !node.selfClosing || attribute.type !== 'JSXAttribute' || attribute.name.name !== 'render') return false
      const owner = attribute.parent.name
      const part = owner.type === 'JSXMemberExpression'
        ? imports.get(owner.object.name) + '.' + owner.property.name
        : imports.get(owner.name)
      return slots.get(part) === node.name.name && (node.name.name === 'textarea' || !node.attributes.length)
    }
    return {
      ImportDeclaration(node) {
        const source = node.source.value
        // xterm owns the terminal grid and selection geometry.
        if (source !== '@xterm/xterm/css/xterm.css' && source.endsWith('.css') && !/^\.\.?\//.test(source)) report(node, styles)
        if (source === 'react') {
          for (const spec of node.specifiers) if (spec.imported?.name === 'createElement') factories.add(spec.local.name)
        }
        if (!base.test(source)) return
        for (const spec of node.specifiers) {
          if (spec.type === 'ImportSpecifier') imports.set(spec.local.name, source + ':' + spec.imported.name)
        }
      },
      ImportExpression(node) {
        if (!shared && base.test(node.source.value)) report(node, behavior)
      },
      CallExpression(node) {
        const name = node.callee.property?.name ?? node.callee.name
        const value = node.arguments[0]?.value
        if (!shared && name === 'require' && base.test(value)) report(node, behavior)
        if (factories.has(name) && (native.has(value) || ['select', 'dialog', 'datalist'].includes(value))) report(node, controls)
      },
      JSXOpeningElement(node) {
        if (native.has(node.name.name) && !allowedSlot(node)) report(node, controls)
      },
      JSXAttribute(node) {
        const value = node.value?.expression ?? node.value
        if (node.name.name === 'role') checkRole(node, value?.value)
      },
      Property(node) {
        if ((node.key.name ?? node.key.value) === 'role') checkRole(node, node.value.value)
      },
      Literal(node) {
        if (typeof node.value === 'string' && /(?:^|\s)tw:/.test(node.value)) report(node, styles)
        if (!frame && typeof node.value === 'string' && edge.test(node.value)) report(node, edges)
      },
      TemplateLiteral(node) {
        if (node.quasis.some(q => /(?:^|\s)tw:/.test(q.value.raw))) report(node, styles)
        if (!frame && node.quasis.some(q => edge.test(q.value.raw))) report(node, edges)
      },
    }
  },
}
