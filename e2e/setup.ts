/**
 * Hook commun aux scénarios E2E : en cas d'échec, capture d'écran pleine page de
 * l'état exact du navigateur dans e2e/__screenshots__/ (publiée comme artefact par la CI).
 */
import { afterEach } from 'vitest';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { currentPage } from './helpers';

const DIR = join(__dirname, '__screenshots__');

afterEach(async ctx => {
  if (ctx.task.result?.state !== 'fail' || !currentPage || currentPage.isClosed()) return;
  mkdirSync(DIR, { recursive: true });
  const name = `${ctx.task.file?.name ?? 'e2e'}--${ctx.task.name}`
    .replace(/[^\p{L}\p{N}._-]+/gu, '_')
    .slice(0, 150);
  try {
    await currentPage.screenshot({ path: join(DIR, `${name}.png`) as `${string}.png`, fullPage: true });
  } catch {
    // La page a pu se fermer entre-temps : la capture est un bonus, pas un échec de plus.
  }
});
