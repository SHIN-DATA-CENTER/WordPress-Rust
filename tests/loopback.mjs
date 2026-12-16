// Synthetic CLI tests only. No browser profile, redirects, shared network
// listener, external HTTP target or shared connection pool.
import { strict as assert } from 'node:assert';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { request } from 'node:http';
import { createInterface } from 'node:readline';

export async function withLoopback(binary,cwd,env,inspect) {
  assert.equal(env.WP_LISTEN,'127.0.0.1:0');
  assert.equal(env.WP_ORIGIN,'http://127.0.0.1:8787');
  const server=spawn(binary,['serve'],{
    cwd,env,windowsHide:true,stdio:['ignore','pipe','inherit']
  });
  const closed=once(server,'close');
  const timeout=setTimeout(()=>server.kill(),90_000);
  try{
    const lines=createInterface({input:server.stdout});
    const first=(await lines[Symbol.asyncIterator]().next()).value||'';
    const match=first.match(/^Listening on http:\/\/127\.0\.0\.1:(\d+);/);
    assert.ok(match,'server did not announce a loopback port');
    async function send(path,expected=200,{cookie,nonce,body,archive=false}={}){
      assert.ok(path.startsWith('/')&&!path.startsWith('//'));
      const headers={host:new URL(env.WP_ORIGIN).host};
      if(cookie)headers.cookie=cookie;
      if(nonce)headers['x-wp-nonce']=nonce;
      if(body){
        headers.origin=env.WP_ORIGIN;
        headers['content-type']='application/json';
      }
      const res=await new Promise((ok,fail)=>{
        const req=request({host:'127.0.0.1',port:Number(match[1]),path,agent:false,
          method:body?'POST':'GET',headers},ok);
        req.setTimeout(8000,()=>req.destroy());
        req.on('error',fail);
        req.end(body?JSON.stringify(body):undefined);
      });
      if(archive){
        const chunks=[];
        let size=0;
        for await(const chunk of res){
          size+=chunk.length;
          assert.ok(size<=4*1024*1024);
          chunks.push(chunk);
        }
        assert.equal(res.statusCode,expected,path+' returned '+res.statusCode);
        return {bytes:Buffer.concat(chunks),headers:res.headers};
      }
      let text='';
      res.setEncoding('utf8');
      for await(const chunk of res)text+=chunk;
      assert.equal(res.statusCode,expected,path+' returned '+res.statusCode);
      return {text,headers:res.headers};
    }
    const anonymous=async(path,expected)=>(await send(path,expected)).text;
    const login=async(log,pwd)=>{
      const result=await send('/wp-login.php',303,{body:{log,pwd}});
      const cookie=result.headers['set-cookie'][0].split(';')[0];
      const {text:nonce}=await send('/wp-admin/admin-ajax.php?action=rest-nonce',200,{cookie});
      assert.equal(nonce.length,64);
      const api=async(route,body,expected=200)=>{
        const {text}=await send('/wp-json/wp/v2/'+route,expected,{cookie,nonce,body});
        return JSON.parse(text);
      };
      api.themeArchive=()=>send('/wp-json/wp-block-editor/v1/export',200,{cookie,nonce,archive:true});
      return api;
    };
    return await inspect(anonymous,login);
  }finally{
    clearTimeout(timeout);
    if(server.exitCode===null&&server.signalCode===null)server.kill();
    await closed;
  }
}
