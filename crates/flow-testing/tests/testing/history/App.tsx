import { mount, Text } from "@intacht/flow";
import { Window } from "@intacht/flow/desktop";

function App() {
  return <Text>Home</Text>;
}

mount(() => <Window id="main">{App}</Window>);
