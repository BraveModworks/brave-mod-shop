# Localization

Use BCP 47 locale tags and ICU MessageFormat for product-owned UI copy.
The manager uses FormatJS (`intl-messageformat`) with typed message keys and
local JSON catalogs. Formatting uses the selected locale; unsupported
preferences fall back to `en-US`.

## Add or change a manager message

1. Add the same key to every catalog in `apps/manager/src/lib/locales`:
   `en-US`, `pt-PT`, `es` and `de`.
2. Use `tr('namespace.key', { count: value })` in Svelte or TypeScript.
   Use full sentences rather than joining translated fragments.
3. Use ICU plural, number, date and time arguments for dynamic copy. For example:

   ```json
   {
     "example.files": "{count, plural, one {# file} other {# files}}"
   }
   ```

   Pass numbers as numbers and dates as `Date` objects. Use locale-specific
   plural rules rather than English singular/plural checks.
4. Run `npm run check:locales`, `npm run check` and `npm run build` from
   `apps/manager`. Test the affected screen in the four languages.

CI checks key and ICU argument parity, parses every message, exercises
formatting and locale selection, and detects newly introduced literal text
in Svelte templates and common accessibility attributes. The checked-in
template inventory records existing debt and technical labels; reduce it as
copy is migrated. Do not increase it to bypass the check. Script-generated
copy, native errors and text supplied by users or developers still require
review. A passing check does not mean the entire application is translated.

The manager's Settings, Updates, Installed, developer preview dialogs and grouped
mod settings controls, Discover, mod details, Developer Studio, first-run setup
and the sample app-update flow use these catalogs. Sample lifecycle action messages and
capability descriptions are localized; author-supplied names and technical IDs
remain unchanged. Some older screens, sample content and native validation messages
still need migration. No remote translation service is used.

## Mod-owned settings text

Use the [version 2 settings translation contract](https://bravemodworks-docs.rrmtools.uk/reference/grouped-settings/)
for developer-supplied group names, field labels and option names.
These bounded strings are rendered literally, not as ICU expressions,
HTML or executable code. Canonical field keys, option values, defaults and
capabilities never change with locale.

Use the same product-owned ICU/BCP 47 convention when adding web UI
localization. Only advertise translations that are available and tested.
