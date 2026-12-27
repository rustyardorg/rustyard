# link.rustyard.store

A Cloudflare Worker that gives contributors their crew role on the Rustyard Discord, through Discord's [Linked Roles](https://docs.discord.com/developers/tutorials/configuring-app-metadata-for-linked-roles).

## What a member does

1. Connect GitHub in Discord, under **User Settings > Connections**.
2. In the Rustyard server, open the server's menu, choose **Linked Roles**, then a role, and authorize.

The role follows the number of merged pull requests in `rustyardorg/rustyard`:

| Role | Merged pull requests |
|---|---|
| Deckhand | 1 |
| Rigger | 3 |
| Crane operator | 10 |
| Foreman | 25 |
| Harbourmaster | 50 |

The count is taken when the member links, so they link again to move up. The same numbers are in `CREW` in `src/page.rs`, which tells members how far they are from the next role.

## How it works

| Request | Answer |
|---|---|
| `GET /` | Sends the member to Discord, which asks them to share their connections. |
| `GET /callback` | Reads the verified GitHub account, counts its merged pull requests, sends the count to Discord and shows the result. |

- GitHub accounts are matched by their permanent ID, not by username, which someone else can take over.
- `src/link.rs` and `src/page.rs` hold the decisions and are covered by `cargo test`. `src/lib.rs` is the Workers shell.

## Privacy

- Nothing is stored. Discord's tokens live only as long as the request.
- Discord receives the GitHub username and the number of merged pull requests.
- Requests are not logged. An error is logged as the failing step and its HTTP status, without the person.
- 20 requests a minute per address.

## Run and test

```sh
cd link-worker
cargo test
npx wrangler dev
```

`wrangler dev` reads `DISCORD_CLIENT_SECRET` and `GITHUB_TOKEN` from `.dev.vars`, which Git ignores. `--var DISCORD_URL:…` and `--var GITHUB_API_URL:…` point it at stand-ins.

## Set up

1. In the [Discord Developer Portal](https://discord.com/developers/applications), create an application. Under **OAuth2**, add the redirect `https://link.rustyard.store/callback`.
2. Put the application's ID in `DISCORD_CLIENT_ID` in `wrangler.jsonc` and deploy.
3. Create a [fine-grained GitHub token](https://github.com/settings/personal-access-tokens/new) with read access to public repositories and no other permission. When it expires, linking fails until it is replaced.
4. In this repository's **Settings > Secrets and variables > Actions**, add the application's client secret as `LINK_DISCORD_CLIENT_SECRET` and the GitHub token as `LINK_GITHUB_TOKEN`. Then run the **Link Worker** workflow on `main` with **Deploy** ticked, which copies both to the Worker. Run it again after changing either one.

   With access to the Cloudflare account, `npx wrangler secret put DISCORD_CLIENT_SECRET` and `npx wrangler secret put GITHUB_TOKEN` set them directly. The next deploy replaces them with the repository's, if those exist.

5. Tell Discord which number the role can ask for. This needs the bot token from the application's **Bot** page, once. The Worker never has it:

   ```sh
   read -rs BOT_TOKEN
   printf 'Authorization: Bot %s' "$BOT_TOKEN" | curl --fail-with-body -X PUT -H @- -H 'Content-Type: application/json' --data @discord-metadata.json https://discord.com/api/v10/applications/<application ID>/role-connections/metadata
   unset BOT_TOKEN
   ```

6. In the application, set **General Information > Linked Roles Verification URL** to `https://link.rustyard.store`.
7. Add the application to the server with the `bot` scope and no permissions. **Requires OAuth2 Code Grant** on the **Bot** page must be off, or Discord refuses.
8. In the server, open **Server Settings > Roles**. For each role above, open **Links**, add the application as a requirement, and set its number of merged pull requests.

## Deploy

`.github/workflows/link-worker.yml` tests every change and deploys from `main`, with the same `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` as [the API](../worker/README.md#deploy). While `DISCORD_CLIENT_ID` or a secret is missing, the page says linking is not open yet.
