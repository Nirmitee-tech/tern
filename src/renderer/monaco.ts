import * as monaco from 'monaco-editor';

(self as unknown as { MonacoEnvironment: monaco.Environment }).MonacoEnvironment = {
  getWorker(_moduleId: string, label: string) {
    let name = 'editor';
    if (label === 'json') name = 'json';
    else if (label === 'css' || label === 'scss' || label === 'less') name = 'css';
    else if (label === 'html' || label === 'handlebars' || label === 'razor') name = 'html';
    else if (label === 'typescript' || label === 'javascript') name = 'ts';
    return new Worker(`./workers/${name}.worker.js`, { name: label });
  },
};

// Files open on their own, without their project, so type errors about imports would be noise.
for (const defaults of [monaco.typescript.typescriptDefaults, monaco.typescript.javascriptDefaults]) {
  defaults.setDiagnosticsOptions({ noSemanticValidation: true, noSyntaxValidation: false });
}
monaco.json.jsonDefaults.setDiagnosticsOptions({ validate: true, allowComments: true, enableSchemaRequest: false });

monaco.editor.defineTheme('tern', {
  base: 'vs-dark',
  inherit: true,
  rules: [
    { token: 'comment', foreground: '6b7486', fontStyle: 'italic' },
    { token: 'keyword', foreground: 'c792ea' },
    { token: 'string', foreground: '8cc67a' },
    { token: 'number', foreground: 'e9a84c' },
    { token: 'type', foreground: '7fb0e6' },
    { token: 'type.identifier', foreground: '7fb0e6' },
    { token: 'delimiter', foreground: '9aa3b5' },
    { token: 'tag', foreground: '7fb0e6' },
    { token: 'attribute.name', foreground: 'e9c46a' },
    { token: 'attribute.value', foreground: '8cc67a' },
    { token: 'key', foreground: '7fb0e6' },
    { token: 'string.key.json', foreground: '7fb0e6' },
    { token: 'string.value.json', foreground: '8cc67a' },
  ],
  colors: {
    'editor.background': '#171b24',
    'editor.foreground': '#d8dde6',
    'editorLineNumber.foreground': '#465064',
    'editorLineNumber.activeForeground': '#9aa3b5',
    'editor.lineHighlightBackground': '#1d2230',
    'editor.lineHighlightBorder': '#00000000',
    'editor.selectionBackground': '#2f4b6e',
    'editor.inactiveSelectionBackground': '#2f4b6e88',
    'editorCursor.foreground': '#e9a84c',
    'editorIndentGuide.background1': '#242a37',
    'editorIndentGuide.activeBackground1': '#3a4254',
    'editorWhitespace.foreground': '#2f3646',
    'editorWidget.background': '#1e2330',
    'editorWidget.border': '#2e3546',
    'editorHoverWidget.background': '#1e2330',
    'editorHoverWidget.border': '#2e3546',
    'editorSuggestWidget.background': '#1e2330',
    'editorSuggestWidget.border': '#2e3546',
    'editorSuggestWidget.selectedBackground': '#2a3244',
    'input.background': '#171b24',
    'input.border': '#2e3546',
    'focusBorder': '#e9a84c88',
    'scrollbar.shadow': '#00000000',
    'scrollbarSlider.background': '#ffffff12',
    'scrollbarSlider.hoverBackground': '#ffffff22',
    'scrollbarSlider.activeBackground': '#ffffff2e',
    'editorGutter.background': '#171b24',
    'diffEditor.insertedTextBackground': '#8cc67a2a',
    'diffEditor.removedTextBackground': '#e5806f2a',
    'diffEditor.insertedLineBackground': '#8cc67a12',
    'diffEditor.removedLineBackground': '#e5806f12',
    'diffEditor.diagonalFill': '#2a314055',
    'diffEditor.unchangedRegionBackground': '#1b202b',
    'editorStickyScroll.background': '#1a1f29',
  },
});

export { monaco };
