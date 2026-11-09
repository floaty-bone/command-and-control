import react from '@vitejs/plugin-react'
import { defineConfig, searchForWorkspaceRoot } from 'vite'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  server: {
    fs: {
      // The geoid grid lives in the repository's `geodesy/`, shared with the node (GEODESY_PLAN step 1): that folder
      // only, not the repository (the nodes' keys are in it).
      allow: [searchForWorkspaceRoot(process.cwd()), '../geodesy'],
    },
  },
})
