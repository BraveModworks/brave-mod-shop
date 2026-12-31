import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath } from 'node:url';

// Tauri expects a fixed port and must not clear the terminal (it prints Rust errors there).
export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  resolve: { alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) } },
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**', '**/engine/**', '**/target/**'] } },
  // The desktop content policy only allows font files, not fonts inlined as data.
  build: {
    target: 'es2022',
    assetsInlineLimit: (file) => (/\.woff2?$/.test(file) ? false : undefined),
    // Every file is a request the desktop window answers itself, so group the small shared ones.
    rolldownOptions: {
      output: {
        codeSplitting: {
          includeDependenciesRecursively: false,
          groups: [
            { name: 'icons', test: /@lucide/ },
            { name: 'controls', test: /node_modules[\\/](bits-ui|@floating-ui|svelte-toolbelt|tabbable|runed)|components[\\/]ui[\\/](?!button)/ }
          ]
        }
      }
    }
  }
});
