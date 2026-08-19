import { spawnSync } from 'child_process';
import * as fs from 'fs';
import * as path from 'path';
import * as os from 'os';

export interface LinkPluginOptions {
  /**
   * Path to the linkc compiler binary. Defaults to 'linkc'.
   */
  compilerPath?: string;
  /**
   * URL of the running Link.ai backend RPC server. Defaults to 'http://localhost:3000'.
   */
  serverUrl?: string;
}

export interface Plugin {
  name: string;
  enforce?: 'pre' | 'post';
  transform(code: string, id: string): Promise<{ code: string; map: null } | null> | { code: string; map: null } | null;
  handleHotUpdate?(ctx: { file: string; modules: any[] }): Promise<any> | any;
}

export function linkPlugin(options: LinkPluginOptions = {}): Plugin {
  const compiler = options.compilerPath || 'linkc';
  const tempDir = path.join(os.tmpdir(), 'link-vite-cache');

  if (!fs.existsSync(tempDir)) {
    fs.mkdirSync(tempDir, { recursive: true });
  }

  return {
    name: 'vite-plugin-link',
    enforce: 'pre',

    async transform(code: string, id: string) {
      if (!id.endsWith('.link')) {
        return null;
      }

      // Generate a unique output directory per .link file
      const hash = Buffer.from(id).toString('base64url');
      const outDir = path.join(tempDir, hash);

      // Invoke linkc build to compile the .link file
      const res = spawnSync(compiler, ['build', id, outDir], {
        encoding: 'utf-8',
      });

      if (res.status !== 0) {
        const errorMsg = res.stderr || res.stdout || 'Error desconocido al compilar archivo .link';
        throw new Error(`[vite-plugin-link] Fallo al compilar ${id}:\n${errorMsg}`);
      }

      const componentsPath = path.join(outDir, 'components.tsx');
      const clientPath = path.join(outDir, 'client.ts');

      let outputJs = '';

      if (fs.existsSync(componentsPath)) {
        let tsxContent = fs.readFileSync(componentsPath, 'utf-8');
        // Transform imports to point to generated client if needed
        tsxContent = tsxContent.replace(
          /from ['"]\.\.\/client['"]/g,
          `from '${clientPath.replace(/\\/g, '/')}'`
        );
        outputJs += tsxContent + '\n';
      }

      if (fs.existsSync(clientPath)) {
        const clientContent = fs.readFileSync(clientPath, 'utf-8');
        outputJs += '\n// Export Client API\n' + clientContent;
      }

      return {
        code: outputJs,
        map: null,
      };
    },

    async handleHotUpdate(ctx: { file: string; modules: any[] }) {
      if (ctx.file.endsWith('.link')) {
        // Trigger full reload or module update on .link edit
        return ctx.modules;
      }
    },
  };
}

export default linkPlugin;
