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
const styles = 'Use complete tw: Tailwind utilities in className and tokens in styles/theme.css. Keep runtime values in style.'
const base = /^@(base-ui|floating-ui)\//

export const rendererControls = {
  meta: { type: 'problem', schema: [] },
  create(context) {
    const shared = context.filename.includes('/renderer/components/')
    const imports = new Map()
    const report = (node, message) => context.report({ node, message })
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
        if (name === 'createElement' && native.has(value)) report(node, controls)
      },
      JSXOpeningElement(node) {
        if (native.has(node.name.name) && !allowedSlot(node)) report(node, controls)
      },
      JSXAttribute(node) {
        const value = node.value?.expression ?? node.value
        if (node.name.name === 'role' && /^(button|switch|radio|radiogroup|toolbar|tab|tablist|tooltip|checkbox|slider|combobox)$/.test(value?.value)) report(node, controls)
        if (node.name.name === 'className' && value?.type === 'TemplateLiteral' &&
          value.quasis.slice(0, -1).some(q => /\btw:\S*$/.test(q.value.raw))) report(node, styles)
      },
    }
  },
}
