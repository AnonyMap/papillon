// Keep the table in JSON. The server reads this same block at compile time.
export const names = {
  "smartServices": { "papillon": "Rites", "industry": "Smart Services" },
  "smartService":  { "papillon": "Rite",  "industry": "Smart Service" },
  "designer":  { "papillon": "Forge",     "industry": "Designer" },
  "processhq": { "papillon": "Orrery", "industry": "Process HQ" },
  "healthcheck": { "papillon": "Augury", "industry": "Health Check" },
  "appPlanner": { "papillon": "Artificer", "industry": "Composer" },
  "assistant":  { "papillon": "Familiar",  "industry": "AI Copilot" },
  "casesetup": { "papillon": "Case Loom", "industry": "Case Management Studio" },
  "aiSkill":   { "papillon": "AI Spell",  "industry": "AI Skill" }
};

let mode = 'papillon';
export function setTerminology(value) { mode = value === 'industry' ? value : 'papillon'; }
export function term(key) { return names[key][mode]; }
export function product(key) { return 'Papillon ' + term(key); }
