// Loads the Orbi engine as index.html does, for tests of modules that draw figures. Import it first. The frame loop stays
// off: fake timers would otherwise run thousands of frames.
import source from '../../../crates/server/assets/orbicore.js?raw';

const script = document.createElement('script');
script.textContent = `${source};window.OrbiCore = Object.create(OrbiCore, { subscribe: { value: () => () => {} } });`;
document.head.append(script);
