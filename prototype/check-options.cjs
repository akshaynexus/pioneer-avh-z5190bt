// Exhaust every selector and both ends of every visible settings slider.
// check-settings.cjs separately verifies pointer targets at five screen widths.
const {chromium} = require(process.env.PLAYWRIGHT_CORE || 'playwright');
const {pathToFileURL} = require('node:url');
const path = require('node:path');
const assert = require('node:assert/strict');
const screen = pathToFileURL(path.resolve(__dirname, '../headunit.html')).href;

function exercise() {
  const counts = {pages:0, lists:0, choices:0, toggles:0, sliders:0};
  const problems = new Set();
  const control = cmd => unit.querySelector('[data-go="pref '+cmd+'"]');
  function press(cmd) {
    const button = control(cmd);
    if (!button || button.disabled) throw Error('Missing action '+cmd+' on '+JSON.stringify(level));
    button.click();
  }
  function open(group, id) {
    // A sound recipe takes the user straight to the graphic EQ.
    if (!control('root')) press('return');
    press('root');
    press('group '+group);
    press('leaf '+id);
  }
  function visible(id) {
    for (const el of unit.querySelectorAll('.pref-row, .pref-row span, .pref-row small, .zone, .zone output, .notice, .categories button')) {
      if (el.clientWidth && (el.scrollWidth>el.clientWidth+2 || el.scrollHeight>el.clientHeight+2)) {
        problems.add(id+' clipped '+el.textContent.slice(0,50));
      }
    }
  }
  function select(id, n) {
    press('open '+id);
    press('select '+id+' '+n);
  }
  function slide(id, n) {
    const input = document.getElementById('opt-'+id);
    input.value = String(n);
    input.dispatchEvent(new Event('input',{bubbles:true}));
    input.dispatchEvent(new Event('change',{bubbles:true}));
    if (getPref(id)!==n) problems.add(id+' expected '+n+' got '+getPref(id));
  }
  for (const group of catalog) for (const section of group.sections) {
    open(group.id,section.id);
    counts.pages++;
    for (const r of section.rows) {
      const id = r.id;
      const current = () => id==='slot' ? c.slot() : getPref(id);
      const initial = current();
      if (r.kind==='choice' || id==='recipe' || id==='slot') {
        counts.lists++;
        const options = id==='recipe' ? profiles : id==='slot' ? ['A','B'] : r.options;
        for (let i=0; i<options.length; i++) {
          select(id,i);
          counts.choices++;
          if (id==='recipe') {
            if (page!=='sound') problems.add('Recipe did not open the equalizer');
            open(group.id,section.id);
          } else if (current()!==i) {
            problems.add(id+' expected '+i+' got '+current());
          }
          visible(id);
        }
        if (id!=='recipe') select(id,initial);
      } else if (r.kind==='toggle') {
        press('toggle '+id);
        if (current()===initial) problems.add(id+' did not toggle');
        visible(id);
        press('toggle '+id);
        if (current()!==initial) problems.add(id+' did not return');
        counts.toggles++;
      } else if (r.kind==='range' && r.unit!=='code') {
        const input = document.getElementById('opt-'+id);
        if (!input) throw Error('Slider missing for '+id);
        // The upper date bound depends on the selected month and year.
        for (const n of [+input.min,+input.max]) {
          slide(id,n);
          visible(id);
        }
        slide(id,initial);
        counts.sliders++;
      }
    }
  }
  const pinned = sections.slice(0,12);
  for (const s of pinned) {
    const group = catalog.find(g=>g.sections.includes(s));
    open(group.id,s.id);
    press('pin '+s.id);
  }
  press('root');
  press('group favorites');
  visible('favorites');
  for (const s of pinned) {
    press('leaf '+s.id);
    if (level.at(-1)[1]!==s.id) problems.add('Favorite missed '+s.id);
    press('back');
  }
  return {counts,problems:[...problems]};
}

(async()=>{
  const browser = await chromium.launch({headless:true});
  try {
    for (const width of [840,360]) {
      const tab = await browser.newPage({viewport:{width,height:780},offline:true,hasTouch:true});
      const errors = [];
      tab.on('pageerror',err=>errors.push(err.message));
      // Keep the local date stable when the test crosses a minute or midnight.
      await tab.clock.setFixedTime(new Date(2026,5,15,12,30));
      await tab.goto(screen);
      const {counts,problems} = await tab.evaluate(exercise);
      assert.deepEqual(errors,[]);
      assert.deepEqual(problems,[]);
      console.log(width, counts, 'and 12 favorites passed');
      await tab.close();
    }
  } finally {
    await browser.close();
  }
})().catch(error=>{console.error(error);process.exitCode=1});
