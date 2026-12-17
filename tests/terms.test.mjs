import test from 'node:test';
import assert from 'node:assert/strict';
import { term, product, setTerminology } from '../web/terms.js';

test('product names follow the boot setting and default safely', () => {
  const labels = () => [product('designer'), ...['artificer', 'familiar', 'casesetup', 'aiSkill'].map(term)];
  const defaults = ['Papillon Forge', 'Artificer', 'Familiar', 'Case Loom', 'AI Spell'];
  assert.deepEqual(labels(), defaults);
  setTerminology('industry');
  assert.deepEqual(labels(), ['Papillon Designer', 'Composer', 'AI Copilot', 'Case Management Studio', 'AI Skill']);
  setTerminology('unknown');
  assert.deepEqual(labels(), defaults);
});
