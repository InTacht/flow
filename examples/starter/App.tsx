import { mount, signal, Text } from "@intacht/flow";
import { Button, Card, Field, Screen, Stack } from "@intacht/flow-ui";

function App() {
  const name = signal("");
  const saved = signal("");
  return (
    <Screen>
      <Text class="text-3xl font-semibold text-foreground">flow</Text>
      <Card title="Profile">
        <Stack>
          <Field
            label="Name"
            testID="name"
            value={name()}
            onChange={(text) => name.set(text)}
            placeholder="Ada"
          />
          <Button label="Save" onPress={() => saved.set(name())} />
        </Stack>
      </Card>
      <Text class="text-base text-foreground">{saved() === "" ? "Nothing saved" : `Saved ${saved()}`}</Text>
    </Screen>
  );
}

mount(App);
