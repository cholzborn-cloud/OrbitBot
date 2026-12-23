import { expect, test } from '@playwright/test';

// Playwright passes environment changes to the dependent project's workers before they import specs.
test('local server and fixtures are ready', async ({ request }, { project }) => {
  const { env } = project.metadata;
  Object.assign(process.env, env);
  expect(await (await request.get('/api/state')).json()).toMatchObject({ computer: 'local' });
  expect(await (await request.get(`${env.SHOP_ORIGIN}/__orders`)).json()).toEqual({ orders: [] });
  expect(await (await request.get(`${env.COMPOSIO_FAKE_URL}/__accounts`)).json()).toMatchObject({
    accounts: expect.arrayContaining([expect.objectContaining({ id: 'ca_fake_gmail', status: 'ACTIVE' })]),
  });
});
