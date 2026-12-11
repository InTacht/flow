import { UrlScheme, openUrl, signal } from "@intacht/flow";
import { Button, Caption, Card, DemoPage, Row } from "../ui";

/**
 * `UrlScheme` of `@intacht/flow`: the URLs of the gallery's scheme (`flow-gallery`, in
 * flow.json `schemes`) that open the app, from the browser, another app or
 * the button here.
 */
export function UrlSchemeDemo() {
  const urls = signal<string[]>([]);
  UrlScheme.on("open", ({ url }) => urls.set([url, ...urls()].slice(0, 5)));
  return (
    <DemoPage
      cards={[
        () => (
          <Card title="Links" subtitle="flow-play:// links open the gallery">
            <Row first>
              <Button label="Open a link" onPress={() => void openUrl(`flow-play://demo/linking?at=${Date.now()}`)} />
            </Row>
            <Caption label={urls()[0] ?? "No link yet"} note={urls().length > 1 ? `${urls().length} links` : undefined} />
          </Card>
        ),
      ]}
    />
  );
}
