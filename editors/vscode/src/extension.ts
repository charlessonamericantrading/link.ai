import * as path from 'path';
import { ExtensionContext, workspace, commands, window } from 'vscode';
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
} from 'vscode-languageclient/node';

let client: LanguageClient;

export function activate(context: ExtensionContext) {
  const command = workspace.getConfiguration('link').get<string>('compilerPath') || 'linkc';

  const serverOptions: ServerOptions = {
    run: { command, args: ['lsp'] },
    debug: { command, args: ['lsp'] },
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [{ scheme: 'file', language: 'link' }],
    synchronize: {
      fileEvents: workspace.createFileSystemWatcher('**/*.link'),
    },
  };

  client = new LanguageClient(
    'linkAiLsp',
    'Link.ai Language Server',
    serverOptions,
    clientOptions
  );

  client.start();

  context.subscriptions.push(
    commands.registerCommand('link.runTests', () => {
      const activeDoc = window.activeTextEditor?.document;
      if (!activeDoc || !activeDoc.fileName.endsWith('.link')) {
        window.showWarningMessage('Abre un archivo .link para ejecutar sus pruebas.');
        return;
      }
      const terminal = window.createTerminal('Link.ai Tests');
      terminal.show();
      terminal.sendText(`${command} test "${activeDoc.fileName}"`);
    }),
    commands.registerCommand('link.build', () => {
      const activeDoc = window.activeTextEditor?.document;
      if (!activeDoc || !activeDoc.fileName.endsWith('.link')) {
        window.showWarningMessage('Abre un archivo .link para compilar los artefactos.');
        return;
      }
      const terminal = window.createTerminal('Link.ai Build');
      terminal.show();
      terminal.sendText(`${command} build "${activeDoc.fileName}" ./dist`);
    }),
    commands.registerCommand('link.mcp', () => {
      const terminal = window.createTerminal('Link.ai MCP Server');
      terminal.show();
      terminal.sendText(`${command} mcp`);
    })
  );
}

export function deactivate(): Thenable<void> | undefined {
  if (!client) {
    return undefined;
  }
  return client.stop();
}
