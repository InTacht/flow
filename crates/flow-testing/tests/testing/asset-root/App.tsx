import { mount, Text } from "@intacht/flow";
import { Window } from "@intacht/flow/desktop";

mount(() => <Window id="main">{() => <Text>The app</Text>}</Window>);
