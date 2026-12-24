# Mailbox

Receives the test emails of the other services over SMTP and keeps them in a SQLite file. Nothing is ever sent on to a real address. It is a smaller [Mailpit](https://github.com/axllent/mailpit), written in Rust.

The web page shows them, and the API is for automatic tests.

## Run it

It needs Rust, which `rustup` installs in the version of `rust-toolchain.toml`, and a C compiler for SQLite.

```sh
cp .env.sample .env # every setting has a default, so this is optional
make run
```

Then point a program at SMTP on `127.0.0.1:1025`, without TLS and with any user name and password, or none.

Open http://127.0.0.1:8025, then try it:

```sh
printf 'Subject: Hello\r\n\r\nYour code is 482913\r\n' |
  curl smtp://127.0.0.1:1025 --mail-from a@example.com --mail-rcpt b@example.com -T -
```

| Command | What it does |
|---|---|
| `make run`, `make run release` | builds, migrates the database, then serves |
| `make build`, `make build release` | builds `target/debug/mailbox` or `target/release/mailbox` |
| `make test` | runs the tests; they need no other program |
| `make lint` | checks the format and looks for common mistakes |
| `make migration name=add_language_to_users` | creates `src/migrations/m<version>_add_language_to_users.rs`, an empty migration, and adds it to the lists in `src/migrations/mod.rs`. It needs a name that says what the migration does |
| `make migration-status` | lists the migrations: `up` ran, `down` didn't, and `(no file)` ran but isn't in this version of the code |
| `mailbox migration run` | only migrates, without starting the service |

A migration is a Rust function, so it can run SQL, change data with Rust code, or do both. Its version is the time the file was created, in nanoseconds since 1970, and never changes afterwards. Mailbox runs every migration that is missing when it starts, in version order, also one that is older than the last one that ran. They share one transaction: when one fails, none is applied.

Every table has its own migration, which creates it with its indexes. Tables come after the ones they refer to. Once a release has a migration, it never changes: a new one changes the table instead, and only that table.

The table `migrations` keeps the version, the description and the time of each one that ran. To change a description, rename the file with it; a test compares the two.

## Safety

The emails hold sign-in codes and links. Mailbox therefore listens on `127.0.0.1` only. Before you set `HOST=0.0.0.0`, set `AUTH_USERNAME` and `AUTH_PWD` for the web page and the API. Anyone who can reach the SMTP port can still put emails in.

The HTML of an email is shown in a closed-off frame. Its scripts never run, and images from the internet load only after a click, so the sender doesn't learn that someone opened it.

## API

Every answer has the envelope of the other services: `code`, `message`, `data`, `app` and `request_id`. IDs are strings and times are UTC with microseconds.

| Route | Does |
|---|---|
| `GET /v1/messages` | lists the messages, newest first |
| `GET /v1/messages/{id}` | one message with `text`, `html`, `headers` and `attachments` |
| `GET /v1/messages/{id}/source` | the email exactly as it arrived |
| `GET /v1/messages/{id}/attachments/{number}` | the content of an attachment, counted from 1 |
| `PATCH /v1/messages/{id}` | marks it as read or unread: `{"is_read": true}` |
| `DELETE /v1/messages/{id}`, `DELETE /v1/messages` | deletes one, or all |
| `GET /v1/events` | server-sent events: `message_created`, `message_updated` and `message_deleted` with the `id`, `messages_deleted`, and `messages_missed` when the page must load again |

The list takes these, and all of them can be combined:

| Query | Means |
|---|---|
| `before_id`, `limit` | the next page: pass on `next_before_id`. `limit` is 1 to 100, normally 20 |
| `recipient` | the whole address, in To, Cc or Bcc |
| `search` | any part of the subject, names, addresses, text or file names, from 3 characters |
| `is_read` | `true` or `false` |

A test can read the last email to an address with `GET /v1/messages?recipient=b@example.com&limit=1`.

A recipient has the `kind` 0 (To), 1 (Cc) or 2 (Bcc). Bcc is everyone who got the email without being in its headers.

## Limits

| What | Limit |
|---|---|
| Emails kept | the newest 500, or `MAX_MESSAGES` |
| Size of an email | 25 MB |
| Recipients of an email | 1,000 |
| SMTP connections at once | 100; the next ones wait |
| Text that the search looks through | the first 100,000 characters |

## Read the code

It has the layers of the identity service, so start where you know the way. For one email, read these files in this order:

1. `src/main.rs` reads the settings and starts everything.
2. `src/router/mod.rs` wires the layers and opens both ports.
3. `src/router/smtp_session.rs` talks SMTP and gets the email.
4. `src/controllers/v1/email_controller.rs` passes it on.
5. `src/services/message_service.rs` saves it in a transaction and tells the open pages.
6. `src/helper/email.rs` reads the subject, text and attachments out of it.
7. `src/repositories/message_repository.rs` has the SQL.

For the web page, read `src/controllers/page_controller.rs`, then `templates/index.html`. The page works in the browser with `assets/app.js` and `assets/style.css`. All of them are inside the program after a build.

| Folder in `src/` | What it holds |
|---|---|
| `config` | reads the environment and opens the database |
| `router` | wires the layers, and serves HTTP and SMTP |
| `controllers` | makes the web page |
| `controllers/v1` | handles the requests under `/v1` and the emails |
| `sanitizers` | reads, normalises and checks requests |
| `services` | the rules |
| `repositories` | the SQL, written out in full |
| `models` | entities, filters, requests and the errors meant for clients |
| `middlewares`, `migrations`, `helper`, `build.rs` | what their names say |

`externals` and `keys` are missing, because mailbox calls no other service and has no keys.

### Rust for Go developers

| Go | Here |
|---|---|
| `if err != nil { return err }` | `?` after the call |
| `fmt.Errorf("find: %w", err)` | `.context("find")?` |
| `nil` for a missing value | `Option`: `Some(value)` or `None` |
| `(value, error)` | `Result`: `Ok(value)` or `Err(error)` |
| `go f()` | `tokio::spawn(f())` |
| `select` | `tokio::select!` |
| `context.Context` that ends | `CancellationToken` |
| `sync.WaitGroup` | `TaskTracker` |
| `defer tx.Rollback()` | nothing: a transaction that isn't committed is rolled back when it goes out of scope |
| `*T` that only reads, or also changes | `&T`, `&mut T` |

An `async` function does nothing until `.await`. And a value has one owner: passing it to a function gives it away, unless you lend it with `&` or copy it with `.clone()`.
