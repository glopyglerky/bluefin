'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),crypto=require('node:crypto');
const {companionInputs}=require('../tools/bundle-device-engine.cjs');
const sha=bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
function fixture(t){
 const root=fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()),'bluefin-engine-inputs-'));
 t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
 const folder='snippets/bluefin-universal-0123456789abcdef';
 const anchor=Buffer.from("export {stopMeshOutput} from './mesh-platform.js';\n");
 const companion=Buffer.from('export function stopMeshOutput() {}\n');
 fs.writeFileSync(path.join(root,'tv-account-platform.js'),anchor);
 fs.writeFileSync(path.join(root,'mesh-platform.js'),companion);
 const generated=[{path:folder+'/tv-account-platform.js',bytes:anchor,sha256:sha(anchor)}];
 return {root,folder,anchor,companion,generated};
}
test('generated TV snippets admit the exact missing fixed repository companion with its own receipt',t=>{
 const f=fixture(t),result=companionInputs(f.generated,f.root);
 assert.equal(f.generated.length,1,'Original wasm-bindgen output remains untouched');
 assert.equal(result.records.length,2);
 const added=result.records.find(record=>record.path===f.folder+'/mesh-platform.js');
 assert.deepEqual(added.bytes,f.companion);assert.equal(added.sha256,sha(f.companion));
 assert.deepEqual(result.sourceInputs.map(record=>record.path),[
  'apps/bluefin-universal/tv-account-platform.js','apps/bluefin-universal/mesh-platform.js']);
 assert.equal(result.sourceInputs[1].sha256,sha(f.companion));
 const repeated=companionInputs(result.records,f.root);assert.equal(repeated.records.length,2);
});
test('a repository companion cannot be borrowed by a changed or ambiguous generated account snippet',t=>{
 const f=fixture(t);
 const changed=[{...f.generated[0],bytes:Buffer.from('different account owner')}];
 assert.throws(()=>companionInputs(changed,f.root),/differs from its repository source/);
 assert.throws(()=>companionInputs([],f.root),/missing or ambiguous/);
 assert.throws(()=>companionInputs([...f.generated,{...f.generated[0],path:'snippets/bluefin-universal-aabb/tv-account-platform.js'}],f.root),/missing or ambiguous/);
 const changedCompanion={path:f.folder+'/mesh-platform.js',bytes:Buffer.from('substituted companion')};
 assert.throws(()=>companionInputs([...f.generated,changedCompanion],f.root),/differs from its repository source/);
});
test('repository companion inputs reject missing files and symlink substitution',t=>{
 const f=fixture(t),file=path.join(f.root,'mesh-platform.js'),elsewhere=path.join(f.root,'elsewhere.js');
 fs.renameSync(file,elsewhere);assert.throws(()=>companionInputs(f.generated,f.root));
 fs.symlinkSync(elsewhere,file);assert.throws(()=>companionInputs(f.generated,f.root));
});
