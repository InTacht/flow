// The bundle runs inside each app iframe, before its first module script.
import * as scope from "../../flow-platform-web/web/browser/scope.js";
globalThis.__flow_browser_bootstrap(scope);
