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
    transform(code: string, id: string): Promise<{
        code: string;
        map: null;
    } | null> | {
        code: string;
        map: null;
    } | null;
    handleHotUpdate?(ctx: {
        file: string;
        modules: any[];
    }): Promise<any> | any;
}
export declare function linkPlugin(options?: LinkPluginOptions): Plugin;
export default linkPlugin;
