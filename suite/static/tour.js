import { term, setTerminology } from './terms.js';
// Shared by the disposable demo and the browser sample, including subfolder installs.
const tour = document.querySelector('#showcases');
const sample = tour.hasAttribute('data-sample');
if (!sample) {
  try {
    const response = await fetch('suite/api/boot');
    setTerminology((await response.json()).terminology);
  } catch (e) { console.error(e); }
}
for (const el of document.querySelectorAll('[data-term]')) el.textContent = term(el.dataset.term);
const steps = [
  ['Common Ground', 'Propose a neighborhood project and ask the fund for a grant.', 'fund', 'portal/fund'],
  ['Northline', 'Choose Alerts only and find a route around the track work.', 'rail', 'portal/rail'],
  ['Pressroom', 'Move a print job from the queue to pickup.', 'pressroom', 'portal/press'],
  ['Night Orchard', 'Choose a pass for two and check the rain plan.', 'orchard', 'portal/orchard'],
  ['Ledger Lane', 'Attach an invoice and check the amounts before filing.', 'invoice-manual', 'sites/ledger', 'ellis'],
  ['Dispatch', 'Select delivery 03 to find its collection point.', 'county', 'sites/county', 'remy'],
  ['Tideworks', 'Filter for vessels unloading and open the Copper Lark manifest.', 'tide', 'sites/tide', 'ira'],
  ['Field Desk tutorial', `Build your own field notebook in ${term('designer')} with the step-by-step guide.`, 'tutorial-form'],
];
const list = document.createElement('ol');
for (const [title, task, image, path, user] of steps) {
  const item = document.createElement('li'), link = document.createElement('a');
  link.href = path ? 'suite/' + path + (sample && user ? '?as=' + user : '') : 'https://github.com/AnonyMap/papillon/blob/main/docs/TUTORIAL.md';
  const shot = document.createElement('img'), label = document.createElement('strong');
  shot.src = 'images/' + image + '.png';
  shot.alt = '';
  label.textContent = title + (user ? ' · ' + user : '');
  link.append(shot, label, task);
  item.append(link);
  list.append(item);
}
tour.append(list);
