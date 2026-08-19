"use strict";
var __createBinding = (this && this.__createBinding) || (Object.create ? (function(o, m, k, k2) {
    if (k2 === undefined) k2 = k;
    var desc = Object.getOwnPropertyDescriptor(m, k);
    if (!desc || ("get" in desc ? !m.__esModule : desc.writable || desc.configurable)) {
      desc = { enumerable: true, get: function() { return m[k]; } };
    }
    Object.defineProperty(o, k2, desc);
}) : (function(o, m, k, k2) {
    if (k2 === undefined) k2 = k;
    o[k2] = m[k];
}));
var __setModuleDefault = (this && this.__setModuleDefault) || (Object.create ? (function(o, v) {
    Object.defineProperty(o, "default", { enumerable: true, value: v });
}) : function(o, v) {
    o["default"] = v;
});
var __importStar = (this && this.__importStar) || (function () {
    var ownKeys = function(o) {
        ownKeys = Object.getOwnPropertyNames || function (o) {
            var ar = [];
            for (var k in o) if (Object.prototype.hasOwnProperty.call(o, k)) ar[ar.length] = k;
            return ar;
        };
        return ownKeys(o);
    };
    return function (mod) {
        if (mod && mod.__esModule) return mod;
        var result = {};
        if (mod != null) for (var k = ownKeys(mod), i = 0; i < k.length; i++) if (k[i] !== "default") __createBinding(result, mod, k[i]);
        __setModuleDefault(result, mod);
        return result;
    };
})();
Object.defineProperty(exports, "__esModule", { value: true });
exports.linkPlugin = linkPlugin;
const child_process_1 = require("child_process");
const fs = __importStar(require("fs"));
const path = __importStar(require("path"));
const os = __importStar(require("os"));
function linkPlugin(options = {}) {
    const compiler = options.compilerPath || 'linkc';
    const tempDir = path.join(os.tmpdir(), 'link-vite-cache');
    if (!fs.existsSync(tempDir)) {
        fs.mkdirSync(tempDir, { recursive: true });
    }
    return {
        name: 'vite-plugin-link',
        enforce: 'pre',
        async transform(code, id) {
            if (!id.endsWith('.link')) {
                return null;
            }
            // Generate a unique output directory per .link file
            const hash = Buffer.from(id).toString('base64url');
            const outDir = path.join(tempDir, hash);
            // Invoke linkc build to compile the .link file
            const res = (0, child_process_1.spawnSync)(compiler, ['build', id, outDir], {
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
                tsxContent = tsxContent.replace(/from ['"]\.\.\/client['"]/g, `from '${clientPath.replace(/\\/g, '/')}'`);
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
        async handleHotUpdate(ctx) {
            if (ctx.file.endsWith('.link')) {
                // Trigger full reload or module update on .link edit
                return ctx.modules;
            }
        },
    };
}
exports.default = linkPlugin;
