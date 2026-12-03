import '@fontsource/ibm-plex-sans/400.css';
import '@fontsource/ibm-plex-sans/500.css';
import '@fontsource/ibm-plex-sans/600.css';
import '@fontsource/jetbrains-mono/400.css';
import '@fontsource/jetbrains-mono/700.css';
import './styles.css';
import { api } from './dom.ts';
import { WelcomeView } from './welcome.ts';
import { WorkspaceView } from './workspace.ts';

async function boot() {
  const mount = document.getElementById('app')!;
  const { workspace, home } = await api.init();
  if (workspace) {
    const view = new WorkspaceView(workspace, home, mount);
    await view.start();
  } else {
    const view = new WelcomeView(home, mount);
    await view.render();
  }
  document.body.dataset.ready = '1';
}

void boot();
