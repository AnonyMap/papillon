// Keep the table in JSON. The server reads this same block at compile time.
export const names = {
  "smartServices": { "papillon": "Auto Steps", "industry": "Smart Services" },
  "smartService":  { "papillon": "Auto Step",  "industry": "Smart Service" },
  "designer":  { "papillon": "Workbench",     "industry": "Designer" },
  "processhq": { "papillon": "Observatory", "industry": "Process HQ" },
  "healthcheck": { "papillon": "Checkup", "industry": "Health Check" },
  "appPlanner": { "papillon": "Artificer", "industry": "Composer" },
  "assistant":  { "papillon": "Guide",  "industry": "AI Copilot" },
  "casesetup": { "papillon": "Case Kit", "industry": "Case Management Studio" },
  "aiSkill":   { "papillon": "AI Ability",  "industry": "AI Skill" }
};

let mode = 'papillon';
export function setTerminology(value) { mode = value === 'industry' ? value : 'papillon'; }
export function term(key) { return names[key][mode]; }
export function product(key) { return 'Papillon ' + term(key); }
