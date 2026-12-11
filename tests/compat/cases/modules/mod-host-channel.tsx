// A case of the API's test suite (docs/dev/compatibility.md): `flow/host`
// on the headless runtime, which runs the app without an embedding app: the
// launch parameters are empty, a listener is added and removed, a post goes
// nowhere and a call of a name flow.json does not grant rejects at once,
// with the `code` `ERR_ACCESS_DENIED` (the grant is checked before whether
// there is a host). Its script checks each.
import { Text, View, signal } from "@intacht/flow";
import { host } from "@intacht/flow";

function App() {
  const calls = signal("not called");
  const failed = signal("none");
  return (
    <View style={{ flex: 1, paddingTop: 64 }}>
      <Text>{`Params: ${Object.keys(host.params).length} ${typeof host.params}`}</Text>
      <Text>{`Calls: ${calls()}`}</Text>
      <Text>{`Call failed: ${failed()}`}</Text>
      <View
        testID="call"
        onPress={() => {
          const off = host.on<{ id: string }>("conversation.open", ({ id }) => failed.set(`opened ${id}`));
          off();
          host.post("analytics", { screen: "home" });
          host.call<{ name: string }>("profile", { id: 7 }).then(
            (profile) => failed.set(`answered ${profile.name}`),
            (e: Error & { code?: string }) => failed.set(`${e.name} ${e.code}`),
          );
          calls.set(`${typeof off}, post done`);
        }}
      >
        <Text>Call</Text>
      </View>
    </View>
  );
}

export default App;
