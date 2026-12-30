(()=>{
 const F=window.__fb;
 const {sleep,clean,vtext,waitFor}=F;
 const main=()=>document.querySelector('[role=main]');
 const dialogs=()=>[...document.querySelectorAll('[role=dialog]')];
 const btnText=b=>clean(b.innerText||'');
 // ---- post composer
 const POST=/^(Post|Đăng|Publier|Publicar|Posten|Veröffentlichen|Pubblica|Plaatsen|Opublikuj|Přidat|Zveřejnit|Pridať|Uverejniť|Paylaş|Опубликовать|Опублікувати|Publicera|Publiser|Julkaise|Postita|Postitus)$/i;
 const NEXT=/^(Next|Tiếp|Tiếp tục|Suivant|Siguiente|Próximo|Seguinte|Weiter|Avanti|Volgende|Dalej|Další|Ďalej|İleri|Далее|Далі|Nästa|Næste|Neste|Seuraava|Järgmine|Edasi)$/i;
 const actionLabel=b=>clean(b.getAttribute('aria-label')||btnText(b));
 const actionControls=d=>[...d.querySelectorAll('[role=button],button')];
 // What the screen shows when a step fails: labels only, never draft text.
 // A control in or around an editor keeps only its aria-label: its innerText would carry the draft.
 const EDITABLE='[contenteditable]:not([contenteditable=false]),textarea,[role=textbox]';
 const safeLabel=b=>clean(b.getAttribute('aria-label')||(b.closest(EDITABLE)||b.querySelector?.(EDITABLE)?'':btnText(b)));
 const composerState=d=>{
  const labels=d?[...new Set(actionControls(d).filter(F.visible).map(b=>safeLabel(b).slice(0,40)).filter(Boolean))].slice(0,14).join(' | '):'';
  const title=d?clean(d.querySelector('[role=heading],h2')?.innerText).slice(0,50):'';
  return ` (dialog "${title}", page language ${document.documentElement?.lang||'unknown'}, buttons: ${labels||'none'})`;
 };
 // In any language the composer card is its text button followed by labelled
 // shortcuts (Live video, Photo/video, ...). Menu buttons such as a profile's
 // "Share a thought..." note are not it. On a profile page the card's top row
 // is the owner's avatar button (no text) beside the text button, with the
 // shortcuts in a second row: the first ancestor holding two buttons is
 // that row alone, so climb until the card holds the shortcuts too, and
 // allow text-less buttons (the avatar) before the trigger.
 const isComposerTrigger=b=>{
  if(window.__fbPostGroup&&(!F.visible(b)||b.closest('[aria-hidden=true],[hidden],[inert]')))return false;
  if(b.getAttribute('aria-label')||b.getAttribute('aria-haspopup')||btnText(b).length<=6)return false;
  let card=b.parentElement;
  while(card&&card.querySelectorAll('[role=button]').length<3)card=card.parentElement;
  const buttons=card?[...card.querySelectorAll('[role=button]')]:[];
  const i=buttons.indexOf(b);
  return i>=0&&buttons.length<=6&&buttons.length-i>=3&&buttons.slice(0,i).every(x=>!btnText(x))&&buttons.slice(i+1).every(x=>x.getAttribute('aria-label'));
 };
 // A group's composer has one switch: Post anonymously. Its prompt changes once Facebook has
 // really swapped the author, which is what proves the switch is on in any language.
 const anonSwitch=()=>{const d=F.composeDialog();const all=d?[...d.querySelectorAll('[role=switch]')].filter(F.visible):[];return all.length===1?all[0]:null;};
 const anonPrompt=()=>F.composeDialog()?.querySelector('[role=textbox]')?.getAttribute('aria-label')||'';
 const anonOn=()=>anonSwitch()?.getAttribute('aria-checked')==='true';
 F.composeAnonymous=async()=>{
  const d=F.composeDialog();if(!d)return 'no composer; nothing was posted';
  const s=await waitFor(anonSwitch,5000,100);
  if(!s)return 'this group does not offer anonymous posts; nothing was posted';
  if(!anonOn()){
   const named=anonPrompt(),known=new Set(actionControls(d));
   s.click();
   // The first use shows a notice inside the composer: its one new labelled action accepts it.
   // Post existed before the switch was pressed, so it can never be taken for that action.
   let accepted=null;
   const on=await waitFor(()=>{
    if(anonOn()&&anonPrompt()!==named)return true;
    const fresh=actionControls(d).filter(b=>!known.has(b)&&F.visible(b)&&F.enabled(b)&&btnText(b));
    if(!accepted&&fresh.length===1){accepted=fresh[0];accepted.click();}
    return null;
   },15000,150);
   if(!on)return 'Facebook did not turn on anonymous posting; nothing was posted'+composerState(d);
  }
  window.__fbAnonymous=anonPrompt();
  return true;
 };
 F.composeGroupCheck=group=>location.pathname.replace(/\/$/,'')===group?true:'the selected group is no longer open; nothing was posted';
 F.composeOpen=async(group=null)=>{
  window.__fbPostGroup=group;window.__fbAnonymous=null;
  if(group){const checked=F.composeGroupCheck(group);if(checked!==true)return checked;}
  const m=await waitFor(()=>main(),15000);
  if(!m)return 'no main';
  // The prompt list covers every language the POST list below recognizes
  // (BlindFB #16: a Czech interface matched none of them, the structural
  // fallback missed the profile card's avatar row, and the region fallback
  // below then clicked a header button whose dialog is titled with the
  // owner's name and holds only Close — "composer did not open").
  const trigger=await waitFor(()=>{
   const all=[...m.querySelectorAll('[role=button]')];
   if(group)return all.find(isComposerTrigger)||null;
   const named=all.find(b=>/^(What.s on your mind|Bạn đang nghĩ gì|Exprimez-vous|Que voulez-vous dire|Что у вас нового|О чём вы думаете|Що у вас нового|Mida sa mõtled|Co máte na mysli|Čo máte na mysli|Was machst du gerade|Qué estás pensando|Que estás pensando|A cosa stai pensando|Co słychać|No que você está pensando|Em que você está pensando|Ne düşünüyorsun|Vad tänker du på|Hva tenker du på|Hvad tænker du på|Mitä mietit|Wat ben je aan het doen)/i.test(btnText(b)))||all.find(isComposerTrigger);
   if(named)return named;
   const regs=[...m.querySelectorAll('[role=region]')];
   for(const r of regs){const h=r.querySelector('h1,h2,h3,h4');if(!h)continue;const b=[...r.querySelectorAll('[role=button]')].find(b=>btnText(b).length>6&&!b.getAttribute('aria-haspopup'));if(b)return b;}
   return null;
  },15000);
  if(!trigger)return 'no composer button';
  // Facebook loads the composer on first use: on a slow connection that takes well over
  // 10 seconds, and a click made before the page is ready does nothing. Click once more.
  const composer=()=>dialogs().find(d=>(!group||F.visible(d)&&!d.closest('[aria-hidden=true],[hidden],[inert]'))&&d.querySelector('[role=textbox]'));
  trigger.click();
  let d=await waitFor(composer,12000);
  if(!d&&trigger.isConnected){trigger.click();d=await waitFor(composer,20000);}
  if(!d)return 'composer did not open'+composerState(dialogs().filter(F.visible).pop());
  // Notes and profile editors also hold a textbox, but only the post composer takes files.
  if(!await waitFor(()=>d.querySelector('input[type=file]'),3000,100))return 'opened the wrong dialog instead of the post composer'+composerState(d)+'; nothing was posted';
  // The publish control is the one action an empty composer disables, whatever its language.
  const off=actionControls(d).filter(b=>F.visible(b)&&!F.enabled(b)&&actionLabel(b)&&!NEXT.test(actionLabel(b)));
  window.__fbPublishLabel=off.length===1?actionLabel(off[0]):null;
  const tb=d.querySelector('[role=textbox]');tb.focus();
  return true;
 };
 F.composeDialog=()=>{const exposed=d=>!window.__fbPostGroup||F.visible(d)&&!d.closest('[aria-hidden=true],[hidden],[inert]');const k=window.__fbComposer;return k&&k.isConnected&&exposed(k)?k:dialogs().find(d=>exposed(d)&&d.querySelector('[role=textbox]'));};
 F.composeFocus=()=>{const d=F.composeDialog();const tb=d&&d.querySelector('[role=textbox]');if(!tb)return false;tb.focus();return true;};
 F.composeCheck=text=>{if(window.__fbAnonymous&&(!anonOn()||anonPrompt()!==window.__fbAnonymous))return 'anonymous posting is no longer on; nothing was posted';if(window.__fbPostGroup){const checked=F.composeGroupCheck(window.__fbPostGroup);if(checked!==true)return checked;}const d=F.composeDialog();if(!d)return 'no composer; nothing was posted';const tb=d.querySelector('[role=textbox]');if(!tb&&window.__fbComposer)return true;const draft=clean(tb.innerText);return draft===clean(text)?true:!draft?'composer text is empty; nothing was posted':'composer text does not match the requested text; nothing was posted';};
 // the bytes arrive beforehand as base64 chunks (upBegin/upChunk in msg.js), one CDP call each
 const uploaded=(name,mime)=>{
  const parts=window.__fbUp;window.__fbUp=null;if(!parts?.length)return null;
  const dt=new DataTransfer();
  dt.items.add(new File(parts.map(p=>{const bin=atob(p);const u8=new Uint8Array(bin.length);for(let i=0;i<bin.length;i++)u8[i]=bin.charCodeAt(i);return u8;}),name,{type:mime}));
  return dt.files;
 };
 F.composeAttach=async(name,mime)=>{
  const files=uploaded(name,mime);
  const d=F.composeDialog();const inp=d&&d.querySelector('input[type=file]');
  if(!inp)return 'no file input';
  if(!files)return 'no data';
  const before=d.querySelectorAll('img[src^="blob:"],video').length;
  inp.files=files;inp.dispatchEvent(new Event('change',{bubbles:true}));
  const ok=await waitFor(()=>d.querySelectorAll('img[src^="blob:"],video').length>before||d.querySelectorAll('img[src^="data:"]').length>0,15000,150);
  return ok?true:'no preview';
 };
 // matched against the first line only: "Friends except..." is a different audience from "Friends".
 // The label sets cover every language the POST list below recognizes (BlindFB #20 was filed from a
 // Czech or Slovak interface, which the original English/French/Vietnamese set missed entirely).
 const AUD={public:/^(Công khai|Public|Publique|Público|Veřejné|Verejné|Publiczne|Öffentlich|Tutti|Openbaar|Herkese Açık|Доступно всем|Публічно|Offentligt|Offentlig|Julkinen|Avalik)$/i,friends:/^(Bạn bè|Friends|Amis|Amigos|Přátelé|Priatelia|Znajomi|Freunde|Amici|Vrienden|Arkadaşlar|Друзья|Друзі|Vänner|Venner|Kaverit|Sõbrad)$/i,me:/^(Chỉ mình tôi|Only me|Moi uniquement|Sólo yo|Solo yo|Somente eu|Jen já|Len ja|Iba ja|Tylko ja|Nur ich|Solo io|Alleen ik|Sadece ben|Только я|Тільки я|Bara jag|Bare meg|Kun mig|Vain minä|Ainult mina)$/i};
F.AUD=AUD;
 const first=t=>clean(t).split('\n')[0].trim();
 F.composeAudience=async(kind)=>{
  const d=F.composeDialog();if(!d)return 'no composer';
  const visible=e=>F.visible(e)&&!e.closest?.('[aria-hidden=true],[hidden],[inert]');
  const audienceButton=()=>{const dialog=F.composeDialog();return dialog&&[...dialog.querySelectorAll('[role=button]')].find(e=>visible(e)&&/\./.test(e.getAttribute('aria-label')||'')&&btnText(e).length>0&&btnText(e).length<30);};
  const ab=audienceButton();
  if(!ab)return 'no audience button';
  if(AUD[kind].test(first(ab.innerText)))return true;
  ab.click();
  const visibleDialogs=()=>dialogs().filter(visible);
  const text=l=>first(l.innerText||l.getAttribute('aria-label')||'');
  // The picker's choices in screen order, innermost element of each (one choice can be a
  // label wrapping a role=radio).
  const choices=()=>{
   const all=[...new Set(visibleDialogs().flatMap(p=>[...p.querySelectorAll('label,[role=radio],[role=option]')]))].filter(l=>visible(l)&&text(l));
   return all.filter(l=>!all.some(other=>other!==l&&l.contains(other)));
  };
  const named=()=>{const m=choices().filter(l=>AUD[kind].test(text(l)));return m.length===1?m[0]:null;};
  // A language the label sets miss: Facebook lists Public first and Friends second, and
  // Only me is the one choice without a description line. The audience button must show
  // the picked choice afterwards, or nothing is posted.
  const placed=()=>{
   const c=choices();if(c.length<3)return null;
   if(kind==='public')return c[0];
   if(kind==='friends')return c[1];
   const bare=c.filter(l=>!clean(l.innerText||'').includes('\n'));
   return bare.length===1?bare[0]:null;
  };
  // The picker loads on first use too: allow a slow connection.
  const lab=await waitFor(named,8000)||await waitFor(()=>named()||placed(),12000);
  if(!lab)return 'audience option not found'+composerState(visibleDialogs().pop()||d);
  const want=text(lab);
  lab.click();
  await sleep(300);
  const done=await waitFor(()=>{
   const buttons=[...new Set(visibleDialogs().flatMap(p=>[...p.querySelectorAll('[role=button],button')]))].filter(b=>visible(b)&&F.enabled(b)&&/^(Done|Xong|Terminé|Hotovo|Готово|Valmis|Listo|Concluir|Fertig|Fine|Klaar|Bitti|Gotowe|Klar|Færdig|Ferdig)$/i.test(first(b.innerText||b.getAttribute('aria-label'))));
   return buttons.length===1?buttons[0]:null;
  },10000);
  if(!done)return 'audience confirmation button not found; nothing was posted'+composerState(visibleDialogs().pop());
  done.click();
  await sleep(200);
  const current=await waitFor(()=>{const b=audienceButton();return b&&(AUD[kind].test(first(b.innerText))||first(b.innerText)===want)},5000);
  return current?true:'audience change not confirmed; nothing was posted';
 };
 // Facebook's editor is layered over the composer. Hidden panels can keep all their buttons mounted.
 const ALT_EDIT_ONE=/^(Edit photos\/videos in your post|Modifier les photos\/vidéos de votre publication|Редактировать фото\/видео в публикации|Muuda postituse fotosid\/videoid)$/i;
 const ALT_EDIT_ALL=/^(Edit all|Tout modifier|Редактировать все|Muuda kõiki)$/i;
 const ALT_EDIT=/^(Edit|Modifier|Редактировать|Muuda)$/i;
 const ALT_TAB=/^(Alternative text|Alt text|Texte alternatif|Texte de remplacement|Альтернативный текст|Asendustekst|Alternatiivtekst)$/i;
 const ALT_DONE=/^(Done|Terminé|Готово|Valmis)$/i;
 F.composeImageAlts=async photos=>{
  const active=e=>F.visible(e)&&!e.closest('[aria-hidden=true],[hidden],[inert]');
  const all=s=>[...document.querySelectorAll(s)].filter(active);
  const buttons=re=>all('[role=dialog] [role=button],[role=dialog] button')
   .filter(b=>re.test(clean(b.getAttribute('aria-label')||btnText(b))));
  const one=items=>items.length===1?items[0]:null;
  const wait=f=>waitFor(f,6000,100);
  const error='Facebook could not save the photo alternative text; nothing was posted';
  const open=await wait(()=>one(buttons(ALT_EDIT_ONE))||one(buttons(ALT_EDIT_ALL)));
  if(!open)return error;
  const grid=ALT_EDIT_ALL.test(clean(open.getAttribute('aria-label')||btnText(open)));
  open.click();
  for(const [index,[name,text]] of photos.entries()){
   if(!text.trim())continue;
   if(grid){
    // The grid becomes accessible before its opening transition accepts clicks.
    await sleep(450);
    const imageEditors=()=>buttons(ALT_EDIT).filter(button=>{
     for(let el=button.parentElement;el&&!el.matches('[role=dialog]');el=el.parentElement){
      const previews=[...el.querySelectorAll('img[alt]')].filter(img=>active(img)&&img.alt);
      if(previews.length)return previews.length===1&&previews[0].alt===name;
     }
     return false;
    });
    const count=photos.filter(([file])=>file===name).length;
    const ordinal=photos.slice(0,index).filter(([file])=>file===name).length;
    const edit=await wait(()=>{const editors=imageEditors();return editors.length===count?editors[ordinal]:null;});
    if(!edit)return error;
    edit.click();
   }
   const tab=await wait(()=>one(buttons(ALT_TAB)));
   if(!tab)return error;
   tab.click();
   const custom=await wait(()=>one(all('[role=dialog] input[type=radio][value=CUSTOM]')));
   if(!custom)return error;
   custom.click();
   const field=await wait(()=>{
    for(let el=custom.parentElement;el&&!el.matches('[role=dialog]');el=el.parentElement){
     const fields=[...el.querySelectorAll('textarea')].filter(active);
     if(fields.length)return fields.length===1&&!fields[0].disabled?fields[0]:null;
    }
    return null;
   });
   if(!field)return error;
   setVal(field,text);
   const done=await wait(()=>custom.checked&&field.value===text?one(buttons(ALT_DONE)):null);
   if(!done)return error;
   done.click();
   if(!await wait(()=>grid?buttons(ALT_EDIT).length>0:one(buttons(ALT_EDIT_ONE))))return error;
  }
  if(grid){
   const done=await wait(()=>one(buttons(ALT_DONE)));
   if(!done)return error;
   done.click();
  }
  return await wait(()=>one(buttons(grid?ALT_EDIT_ALL:ALT_EDIT_ONE)))?true:error;
 };
 // The label sets cover every language the POST list above recognizes
 // (BlindFB #13: these three lists knew only English, Vietnamese and French,
 // so on a Czech interface an existing friend's Friends button matched
 // nothing and friend-add reported "no Add friend button on this profile"
 // for a person already in the user's friend list; the Friends set is the
 // AUD.friends set above, which already knew Czech and Slovak).
 const FRIEND_ADD=/^(Add friend|Thêm bạn bè|Ajouter un ami|Ajouter|Añadir a amigos|Agregar a amigos|Freund hinzufügen|Aggiungi agli amici|Vriend toevoegen|Dodaj do znajomych|Přidat si mezi přátele|Přidat přítele|Pridať si medzi priateľov|Pridať priateľa|Adicionar amigo|Adicionar aos amigos|Arkadaş ekle|Добавить в друзья|Додати в друзі|Lägg till vän|Legg til venn|Tilføj ven|Lisää kaveriksi|Lisää ystäväksi)$/i;
 const FRIEND_SENT=/^(Friend request sent|Request sent|Cancel request|Đã gửi lời mời kết bạn|Demande envoyée|Annuler la demande|Solicitud enviada|Cancelar solicitud|Freundschaftsanfrage gesendet|Anfrage gesendet|Richiesta inviata|Annulla richiesta|Verzoek verzonden|Verzoek annuleren|Wysłano zaproszenie|Anuluj zaproszenie|Žádost odeslána|Žádost o přátelství odeslána|Zrušit žádost|Žiadosť odoslaná|Žiadosť o priateľstvo odoslaná|Zrušiť žiadosť|Solicitação enviada|Cancelar solicitação|İstek gönderildi|İsteği iptal et|Заявка отправлена|Отменить заявку|Запит надіслано|Скасувати запит|Förfrågan skickad|Avbryt förfrågan|Forespørsel sendt|Avbryt forespørsel|Anmodning sendt|Annuller anmodning|Pyyntö lähetetty|Peruuta pyyntö)$/i;
 const FRIEND_IS=/^(Friends|Bạn bè|Amis|Amigos|Přátelé|Priatelia|Znajomi|Freunde|Amici|Vrienden|Arkadaşlar|Друзья|Друзі|Vänner|Venner|Kaverit|Sõbrad)$/i;
 F.FRIEND={add:FRIEND_ADD,sent:FRIEND_SENT,is:FRIEND_IS};
 // Only the profile header's own button counts: above the tab strip where the profile has one, and
 // never in a feed, list or dialog, whose Add friend buttons belong to other people.
 const friendButton=()=>{const m=main();if(!m)return null;const tl=m.querySelector('[role=tablist]');return [...m.querySelectorAll('[role=button]')].filter(x=>!x.closest('[role=tablist],[role=feed],[role=list],[role=article],[role=dialog]')&&(!tl||tl.compareDocumentPosition(x)&Node.DOCUMENT_POSITION_PRECEDING)).find(x=>{const t=btnText(x).split('\n')[0].trim();return FRIEND_ADD.test(t)||FRIEND_SENT.test(t)||FRIEND_IS.test(t);})||null;};
 F.friendState=()=>{const b=friendButton();if(!b)return 'no-button';const t=btnText(b).split('\n')[0].trim();if(FRIEND_IS.test(t))return 'friends';if(FRIEND_SENT.test(t))return 'requested';if(FRIEND_ADD.test(t))return 'can-add';return 'no-button';};
 F.friendAdd=async()=>{const st=F.friendState();if(st!=='can-add')return st;const b=friendButton();if(!b)return 'no-button';b.click();const ok=await waitFor(()=>{const s=F.friendState();return s==='requested'||s==='friends'?s:null;},8000,200);return ok||'unconfirmed';};
 // What the profile actually shows when no friend button is recognized:
 // labels only, so the error names the unrecognized state instead of
 // claiming there is no Add friend button (composerState pattern).
 F.friendButtonLabels=()=>{const m=main();if(!m)return '';return [...new Set([...m.querySelectorAll('[role=button]')].map(b=>btnText(b).split('\n')[0].trim()).filter(Boolean))].slice(0,14).join(' | ');};
 // ---- group join / leave: the header button cycles Join group -> Requested
 // (private, approval needed) or Joined; leaving goes through the Joined menu
 const G_JOIN=/^(Join group|Join|Tham gia nhóm|Rejoindre le groupe|Rejoindre)$/i;
 const G_JOINED=/^(Joined|Đã tham gia|Membre)$/i;
 const G_PENDING=/^(Requested|Pending|Cancel request|Đã yêu cầu|Demande envoyée|Annuler la demande)$/i;
 const G_LEAVE=/^(Leave group|Rời khỏi nhóm|Quitter le groupe)$/i;
 const groupButton=()=>{const m=main();if(!m)return null;const bs=[...m.querySelectorAll('[role=button]')].map(b=>({b,t:clean(b.innerText||'').split('\n')[0].trim()}));const j=bs.find(x=>G_JOINED.test(x.t));if(j)return j.b;const p=bs.find(x=>G_PENDING.test(x.t));if(p)return p.b;const a=bs.find(x=>G_JOIN.test(x.t));return a?a.b:null;};
 F.groupState=()=>{const b=groupButton();if(!b)return 'none';const t=clean(b.innerText||'').split('\n')[0].trim();if(G_JOINED.test(t))return 'joined';if(G_PENDING.test(t))return 'pending';if(G_JOIN.test(t))return 'can-join';return 'none';};
 // a membership-question dialog: a text field or a choice; a form of choices only has no text field
 const QUESTION='textarea,[role=textbox],input[type=text],[role=radiogroup],[role=radio],input[type=radio]';
 const questionDialog=()=>dialogs().find(d=>d.querySelector(QUESTION));
 F.groupJoin=async()=>{
  const st=F.groupState();if(st!=='can-join')return st;
  const b=groupButton();if(!b)return 'none';b.click();
  const out=await waitFor(()=>{
   const s=F.groupState();if(s==='joined')return 'joined';if(s==='pending')return 'pending';
   if(questionDialog())return 'questions';
   return null;
  },10000,250);
  if(out==='questions'){
   // membership questions: report them and back out; answering is the user's
   // call. Prompts are labels, headings or plain spans — never button text,
   // and a wrapper that repeats a prompt verbatim is dropped.
   const d=questionDialog();
   let qs=[...d.querySelectorAll('label,[role=heading],span')].filter(e=>!e.closest('[role=button]')).map(e=>clean(e.innerText||'')).filter(t=>t&&t.length>3&&t.length<200);
   qs=[...new Set(qs)].filter(t=>!qs.some(o=>o!==t&&t.includes(o)));
   const cancel=[...d.querySelectorAll('[role=button]')].find(x=>/^(Cancel|Hủy|Annuler|Close|Đóng|Fermer)$/i.test(clean(x.innerText||'')));
   if(cancel)cancel.click();
   return 'questions:'+JSON.stringify(qs.slice(0,6));
  }
  return out||'unconfirmed';
 };
 // ---- group creation (/groups/create/): name field, a privacy combobox
 // (Public, or Private with Visible/Hidden under it), then Create. The
 // request is only confirmed by landing on the new group's own page, so
 // nothing is reported created on the form itself.
 const GC_NAME=/^(Group name|Название группы|Grupi nimi|Nom du groupe|Nome do grupo|Gruppenname)$/i;
 const GC_PRIVACY=/^(Choose privacy|Выберите конфиденциальность|Vali privaatsus|Loo konfidentsiaalsus|Choisissez la confidentialité|Escolhe a privacidade|Privatsphäre auswählen)$/i;
 const GC_PUBLIC=/^(Public|Публичная|Avalik|Publique|Público)$/i;
 const GC_PRIVATE=/^(Private|Приватная|Privaat|Privé|Privado|Privat)$/i;
 const GC_HIDDEN=/^(Hidden|Скрытая|Peidetud|Masqué|Masqueado)$/i;
 const GC_CREATE=/^(Create|Создать|Loo|Créer|Erstelle|Criar|Create group)$/i;
 // The name field is the form's only text input (the friends search boxes are
 // type=search); the privacy picker is a label element labelled "Choose
 // privacy" via aria-labelledby, not aria-label.
 const gcField=()=>[...document.querySelectorAll('input[type=text],[role=textbox]')].find(e=>F.visible(e)&&(GC_NAME.test(e.getAttribute('aria-label')||'')||e.tagName==='INPUT'));
 const gcPrivacy=()=>[...document.querySelectorAll('[role=combobox]')].find(e=>F.visible(e)&&e.tagName==='LABEL'&&(GC_PRIVACY.test(e.getAttribute('aria-label')||'')||GC_PRIVACY.test((e.innerText||'').trim().split('\n')[0])||e.getAttribute('aria-labelledby')&&GC_PRIVACY.test(clean(document.getElementById(e.getAttribute('aria-labelledby'))?.innerText||''))));
 F.groupCreate=async(name,privacy,hidden,dry)=>{
  if(!/^\/(groups)\/create\/?$/.test(location.pathname))return 'not on the create form';
  const field=await waitFor(gcField,12000);
  if(!field)return 'no group name field on this page';
  setVal(field,name);
  const pick=await waitFor(gcPrivacy,12000);
  if(!pick)return 'no privacy picker on this page';
  pick.click();
  // option rows are plain divs whose label is an exact text span; a click on
  // the text element bubbles to the row, so the text element is the target
  const option=async re=>{const el=await waitFor(()=>{const all=[...document.querySelectorAll('span,div')].filter(e=>e.innerText&&re.test(clean(e.innerText).split('\n')[0].trim())&&F.visible(e));return all.find(e=>e.children.length===0)||all.find(e=>e.children.length===1)||all[0];},8000);if(el)el.click();return !!el;};
  const want=privacy==='private'?'Private':'Public';
  const re=privacy==='private'?GC_PRIVATE:GC_PUBLIC;
  if(!await option(re))return 'no '+want+' privacy option';
  if(privacy==='private'){
   // Private opens with Visible chosen; Hidden is one step deeper under it
   const GC_VISIBLE=/^(Visible|Видимая|Nähtav|Visible|Visível)$/i;
   if(!await option(GC_VISIBLE))return 'no Visible option under Private';
   await sleep(300);
   if(hidden&&!await option(GC_HIDDEN))return 'no Hidden option under Private';
  }
  if(dry)return 'form-filled';
  await sleep(300);
  const create=await waitFor(()=>[...main().querySelectorAll('[role=button]')].find(b=>GC_CREATE.test(clean(b.innerText||'').split('\n')[0].trim())&&F.visible(b)),8000);
  if(!create)return 'no Create button on this page';
  create.click();
  const home=await waitFor(()=>{const p=location.pathname.replace(/\/$/,'');return p.startsWith('/groups/')&&!/^\/groups\/(create|joins|feed|discover|search|yourgroups)$/.test(p)?'https://www.facebook.com'+p:null;},90000,500);
  return home?'created\t'+home:'unconfirmed';
 };
 // ---- group invitations: the Invite dialog suggests friends, searches by
 // name, counts the selection, and only sends on Send invites. A name is
 // selected only when exactly one visible row matches it exactly.
 const GI_INVITE=/^(Invite|Пригласить|Kutsu|Inviter)$/i;
 const GI_SEARCH=/^(Search for friends by name|Поиск друзей по имени|Otsi sõpru nime järgi|Rechercher des amis par nom)$/i;
 const GI_SEND=/^(Send invites?|Отправить приглашения|Saada kutsed?|Envoyer les invitations?)$/i;
 const GI_CANCEL=/^(Cancel|Отмена|Tühista|Annuler)$/i;
 const giCount=d=>{const m=(d.innerText||'').match(/(\d+)\s+(friend|друг|друзей|sõber|sõpra|ami)/i);return m?parseInt(m[1],10):null;};
 F.groupInvite=async(names,dry)=>{
  const st=F.groupState();
  // Admins see Invite/Share/More instead of a membership button, so their
  // state reads 'none'; an Invite button on the page still proves membership.
  const inviteBtn=()=>[...document.querySelectorAll('[role=main] [role=button]')].find(b=>GI_INVITE.test(clean(b.innerText||'').split('\n')[0].trim())&&F.visible(b));
  if(st==='none'&&!inviteBtn())return 'no group membership button on this page';
  if(st!=='joined'&&st!=='none')return 'not a member of this group; nothing was sent';
  const open=await waitFor(()=>inviteBtn(),10000);
  if(!open)return 'no Invite button on this group page';
  open.click();
  // The new invite dialog lists two cards (friends, email); the friends card
  // opens a suggested list with no search field. Older pages show a search
  // field instead, so selection below handles both.
  const friendCard=()=>[...document.querySelectorAll('[role=button],[role=menuitem]')].find(b=>/Invite Facebook friends/i.test(b.innerText||'')&&F.visible(b));
  const card=await waitFor(()=>friendCard(),5000);
  if(card)card.click();
  const hasInput=x=>!!x.querySelector('input[type=text]');
  const dialog=async()=>{const d=await waitFor(()=>{for(const x of dialogs()){if(hasInput(x)||/friends selected/i.test(x.innerText||''))return x;}return null;},10000);return d||'no Invite dialog';};
  let d=await dialog();if(d==='no Invite dialog')return d;
  let picked=0;
  for(const name of names){
   const search=hasInput(d)?await waitFor(()=>d.querySelector('input[type=text]'),8000):null;
   if(search){setVal(search,'');setVal(search,name);}
   const row=await waitFor(()=>{const hits=[...d.querySelectorAll('div,span')].filter(e=>e.children.length===0&&clean(e.innerText||'')===clean(name)&&F.visible(e));return hits.length===1?hits[0]:null;},search?8000:5000);
   if(!row){
    const hits=[...d.querySelectorAll('div,span')].filter(e=>e.children.length===0&&clean(e.innerText||'')===clean(name)&&F.visible(e));
    const cancel=[...d.querySelectorAll('[role=button]')].find(b=>GI_CANCEL.test(clean(b.innerText||'')));
    if(cancel)cancel.click();
    return hits.length>1?`more than one "${name}" matches; nothing was sent`:`no friend named "${name}"; nothing was sent`;
   }
   row.click();
   const want=picked+1;
   const ok=await waitFor(()=>giCount(d)===want?true:null,8000);
   if(!ok){
    const cancel=[...d.querySelectorAll('[role=button]')].find(b=>GI_CANCEL.test(clean(b.innerText||'')));
    if(cancel)cancel.click();
    return `selection for "${name}" was not confirmed; nothing was sent`;
   }
   picked=want;
   d=await dialog();
   if(d==='no Invite dialog')return 'invite dialog closed unexpectedly; nothing was sent';
  }
  if(dry){
   const cancel=[...d.querySelectorAll('[role=button]')].find(b=>GI_CANCEL.test(clean(b.innerText||'')));
   if(cancel)cancel.click();
   return 'selected\t'+picked;
  }
  const send=await waitFor(()=>[...d.querySelectorAll('[role=button]')].find(b=>GI_SEND.test(clean(b.innerText||'').split('\n')[0].trim())&&F.visible(b)),8000);
  if(!send){
   const cancel=[...d.querySelectorAll('[role=button]')].find(b=>GI_CANCEL.test(clean(b.innerText||'')));
   if(cancel)cancel.click();
   return 'no Send invites button; nothing was sent';
  }
  send.click();
  const gone=await waitFor(()=>dialogs().every(x=>x!==d)?true:null,15000);
  return gone?'invited\t'+picked:'send not confirmed; check the group before trying again';
 };
 F.groupLeave=async()=>{
  const st=F.groupState();if(st!=='joined')return st;
  const b=groupButton();if(!b)return 'none';b.click();
  const item=await waitFor(()=>[...document.querySelectorAll('[role=menuitem],[role=menu] [role=button]')].find(i=>G_LEAVE.test(clean(i.innerText||'').split('\n')[0].trim())),6000);
  if(!item)return 'no-leave-item';
  item.click();
  const confirm=await waitFor(()=>{for(const d of dialogs()){const c=[...d.querySelectorAll('[role=button]')].find(x=>G_LEAVE.test(clean(x.innerText||'').split('\n')[0].trim()));if(c)return c;}return null;},6000);
  if(!confirm)return 'no-confirm';
  confirm.click();
  const ok=await waitFor(()=>F.groupState()==='can-join'?'left':null,10000,250);
  return ok||'unconfirmed';
 };
 // answer a group's membership questions and submit: choice questions
 // (radio groups) take the answer whose text matches an option; the rest
 // are text fields filled in order. Nothing is invented — a missing answer
 // leaves its field empty and Facebook's own validation complains.
 F.groupApply=async(answers)=>{
  let st=F.groupState();
  if(st==='joined')return 'joined';if(st==='pending')return 'pending';
  if(st==='can-join'){const b=groupButton();if(!b)return 'none';b.click();}
  const dlg=questionDialog;
  const d=await waitFor(dlg,10000);
  if(!d){
   const s=await waitFor(()=>{const x=F.groupState();return x==='joined'||x==='pending'?x:null;},4000,250);
   return s||'no-questions';
  }
  // one answer per question, in the order the form shows them (choices and text fields mixed)
  let ai=0;
  const questions=[...d.querySelectorAll('[role=radiogroup],textarea,input[type=text],[role=textbox]')].filter(e=>F.visible(e)&&(e.matches('[role=radiogroup]')||!e.closest('[role=radiogroup]')));
  for(const q of questions){
   const want=answers[ai++];if(want==null)break;
   if(q.matches('[role=radiogroup]')){
    const w=want.toLowerCase();if(!w)continue;
    const opt=[...q.querySelectorAll('[role=radio],[role=checkbox],label')].find(o=>clean(o.innerText||o.getAttribute('aria-label')||'').toLowerCase().includes(w));
    if(opt)opt.click();
   }
   else if(q.tagName==='TEXTAREA'||q.tagName==='INPUT')setVal(q,want);
   else{q.focus();document.execCommand('selectAll',false,null);document.execCommand('insertText',false,want);}
  }
  const submit=[...d.querySelectorAll('[role=button]')].find(x=>/^(Submit|Submit answers|Send|Gửi|Envoyer|Soumettre)$/i.test(clean(x.innerText||'')));
  if(!submit)return 'no-submit';
  submit.click();
  const done=await waitFor(()=>{const s=F.groupState();if(s==='joined')return 'joined';if(s==='pending')return 'pending';if(!dlg())return 'submitted';return null;},10000,250);
  return done||'unconfirmed';
 };
 // ---- marketplace listing message: the listing's Message button opens a
 // chat popover; the text is typed by the caller, Enter sends it
 F.listingMessageOpen=async()=>{
  const btn=await waitFor(()=>[...document.querySelectorAll('[role=main] [role=button]')].find(b=>/^Message/i.test(clean(b.innerText||b.getAttribute('aria-label')||''))),12000);
  if(!btn)return 'no message button on this listing';
  btn.click();
  const box=await waitFor(()=>{for(const d of dialogs()){const tb=d.querySelector('[role=textbox][contenteditable=true]');if(tb)return tb;}return null;},10000);
  if(!box)return 'message composer did not open';
  box.focus();
  window.__fbListingBox=box;
  return true;
 };
 // copies of `text` in the open chat: counted before the send, so a copy already in the
 // conversation is never taken for the new message
 const listingCopies=text=>{const want=clean(text).toLowerCase();return [...document.querySelectorAll('[role=dialog] [role=log] *,[role=dialog] [role=article]')].filter(e=>clean(e.innerText||'').toLowerCase()===want&&![...e.children].some(c=>clean(c.innerText||'').toLowerCase()===want)).length};
 F.listingMessageCount=listingCopies;
 // sent = one more copy than before, and Facebook emptied the composer (a blocked send keeps it)
 F.listingMessageSent=(text,before=0)=>{
  const box=window.__fbListingBox;
  return listingCopies(text)>before&&!(box&&box.isConnected&&clean(box.innerText||''));
 };
 // ---- marketplace listing form (/marketplace/create/item): labelled text
 // fields, Condition and Category pickers, one file input for photos/video
 const setVal=(el,v)=>{const proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;const set=Object.getOwnPropertyDescriptor(proto,'value').set;set.call(el,v);el.dispatchEvent(new Event('input',{bubbles:true}));el.dispatchEvent(new Event('change',{bubbles:true}));};
 const sellField=lab=>[...document.querySelectorAll('input,textarea')].find(e=>new RegExp('^'+lab+'$','i').test(e.getAttribute('aria-label')||'')||new RegExp('^'+lab,'i').test(e.getAttribute('placeholder')||''));
 F.sellSet=(field,value)=>{const el=sellField(field);if(!el)return 'no '+field+' field';setVal(el,value);return true;};
 const SELL_COND={new:/^(New|Mới|Neuf)$/i,'like-new':/^(Used\s*[-–]\s*like new|Đã qua sử dụng\s*[-–]\s*như mới|Occasion\s*[-–]\s*comme neuf)$/i,good:/^(Used\s*[-–]\s*good|Đã qua sử dụng\s*[-–]\s*tốt|Occasion\s*[-–]\s*bon état)$/i,fair:/^(Used\s*[-–]\s*fair|Đã qua sử dụng\s*[-–]\s*khá|Occasion\s*[-–]\s*état correct)$/i};
 F.sellPick=async(kind,name)=>{
  const btn=[...document.querySelectorAll('[role=button]')].find(b=>new RegExp('^'+kind,'i').test(b.getAttribute('aria-label')||clean(b.innerText||'')));
  if(!btn)return 'no '+kind+' picker';
  btn.click();
  const opts=()=>[...document.querySelectorAll('[role=option],[role=listbox] [role=button],[role=menuitem]')];
  let list=await waitFor(()=>opts().length?opts():null,6000);
  if(!list)return kind+' options never opened';
  if(kind==='category'){
   const search=document.querySelector('input[type=search],[role=listbox] input,[role=dialog] input');
   if(search&&name){setVal(search,name);await sleep(700);list=opts();}
   const want=name.toLowerCase();
   const hit=list.find(o=>clean(o.innerText||'').toLowerCase()===want)||list.find(o=>clean(o.innerText||'').toLowerCase().includes(want));
   if(!hit)return 'category not found; options: '+list.map(o=>clean(o.innerText||'')).filter(Boolean).slice(0,12).join(' | ');
   hit.click();await sleep(300);return true;
  }
  const re=SELL_COND[name];if(!re)return 'bad condition '+name;
  const hit=list.find(o=>re.test(clean(o.innerText||'')));
  if(!hit)return 'condition not found; options: '+list.map(o=>clean(o.innerText||'')).filter(Boolean).slice(0,8).join(' | ');
  hit.click();await sleep(300);return true;
 };
 F.sellAttach=async(name,mime)=>{
  const files=uploaded(name,mime);
  const inp=document.querySelector('[role=main] input[type=file],input[type=file]');
  if(!inp)return 'no file input';
  if(!files)return 'no data';
  const before=document.querySelectorAll('img[src^="blob:"]').length;
  inp.files=files;inp.dispatchEvent(new Event('change',{bubbles:true}));
  const ok=await waitFor(()=>document.querySelectorAll('img[src^="blob:"]').length>before,20000,200);
  return ok?true:'no preview after attach';
 };
 const sellBtn=re=>[...document.querySelectorAll('[role=button]')].find(b=>re.test(clean(b.innerText||b.getAttribute('aria-label')||''))&&F.enabled(b));
 F.sellNext=async()=>{
  const nx=sellBtn(/^(Next|Tiếp|Suivant)$/i);if(!nx)return 'no Next button (a required field is missing?)';
  nx.click();
  const pub=await waitFor(()=>sellBtn(/^(Publish|Đăng|Publier)$/i),10000,200);
  return pub?true:'Publish step never appeared';
 };
 F.sellPublish=async()=>{
  const pub=sellBtn(/^(Publish|Đăng|Publier)$/i);if(!pub)return 'no Publish button';
  pub.click();
  const done=await waitFor(()=>{
   if(/\/marketplace\/item\//.test(location.pathname))return location.pathname;
   const t=clean(document.body.innerText||'');
   if(/listing is (now )?live|your listing has been published|đã đăng tin/i.test(t))return 'live';
   return null;
  },30000,300);
  return done||'publish not confirmed';
 };
 const postButtons=()=>{const d=F.composeDialog();return d?actionControls(d).filter(b=>{if(!F.visible(b))return false;const l=actionLabel(b);return POST.test(l)||l===window.__fbPublishLabel;}):[];};
 // ---- follow: a public figure shows Follow / Following in the profile header; a person who
 // also takes friend requests keeps Follow / Unfollow in the header's "…" menu. Only controls
 // above the tab strip belong to the requested profile (as for friend-add).
 const FOLLOW=/^(Follow|Suivre|Theo dõi|Sledovat|Sledovať|Подписаться|Jälgi)$/i;
 const FOLLOWING=/^(Following|Abonné|Abonnée|Abonné\(e\)|Đang theo dõi|Sledujete|Вы подписаны|Jälgid)$/i;
 const UNFOLLOW=/^(Unfollow|Ne plus suivre|Se désabonner|Bỏ theo dõi|Přestat sledovat|Prestať sledovať|Отписаться|Отменить подписку|Lõpeta jälgimine)$/i;
 const headerButtons=()=>{const m=main();const tl=m&&m.querySelector('[role=tablist]');if(!tl)return [];return [...m.querySelectorAll('[role=button]')].filter(x=>!x.closest('[role=tablist],[role=feed],[role=list],[role=article],[role=dialog]')&&(tl.compareDocumentPosition(x)&Node.DOCUMENT_POSITION_PRECEDING)&&F.visible(x));};
 const followButtons=()=>headerButtons().filter(x=>FOLLOW.test(first(btnText(x)))||FOLLOWING.test(first(btnText(x))));
 const openMenu=()=>[...document.querySelectorAll('[role=menu]')].filter(F.visible).pop()||null;
 const closeMenu=async()=>{if(!openMenu())return;(document.activeElement||document.body).dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',code:'Escape',keyCode:27,bubbles:true}));await waitFor(()=>!openMenu(),1500,100);};
 const menuItem=(m,re)=>m&&[...m.querySelectorAll('[role=menuitem]')].find(i=>F.visible(i)&&re.test(first(btnText(i))))||null;
 // open each header "…" menu until one holds Follow or Unfollow; that menu stays open
 // the header's "…" menu button sits beside the tab strip, after it in the page: it counts when
 // it is nearer the tab strip than the first post is (posts and footers have menus too)
 const headerMenus=()=>{
  const m=main();const tl=m&&m.querySelector('[role=tablist]');if(!tl)return [];
  // a menu beside the tab strip shares a container with it that holds no post: posts, with or
  // without an article role, are found the way the feed finds them
  const cards=F.postCards?F.postCards():[];
  const header=x=>{let a=tl;while(a&&!a.contains(x))a=a.parentElement;return !!a&&!a.querySelector('[role=article],[role=feed]')&&!cards.some(c=>a.contains(c))};
  const before=x=>tl.compareDocumentPosition(x)&Node.DOCUMENT_POSITION_PRECEDING;
  // a friend's Unfollow is in the menu of the header's own Friends button
  const friends=headerButtons().filter(x=>FRIEND_IS.test(first(btnText(x))));
  return [...friends,...[...m.querySelectorAll('[aria-haspopup=menu][role=button]')].filter(x=>F.visible(x)&&!x.closest('[role=tablist],[role=feed],[role=list],[role=article],[role=dialog]')&&(before(x)||header(x)))];
 };
 const followMenu=async()=>{
  for(const b of headerMenus()){
   F.press(b);
   const m=await waitFor(()=>{const m=openMenu();return menuItem(m,FOLLOW)||menuItem(m,UNFOLLOW)?m:null;},3000,100);
   if(menuItem(m,FOLLOW)||menuItem(m,UNFOLLOW))return m;
   await closeMenu();
  }
  return null;
 };
 // 'following', 'can-follow', 'no-follow' (this profile offers neither), 'ambiguous' or 'no-profile'
 F.followState=async()=>{
  if(!await waitFor(()=>main()&&main().querySelector('[role=tablist]'),15000))return 'no-profile';
  // the header's controls mount after the tab strip, and another header menu can be there
  // before the Follow control is: look again until the deadline
  const until=Date.now()+5000;
  for(;;){
   const hb=followButtons();
   if(hb.length>1)return 'ambiguous';
   if(hb.length)return FOLLOWING.test(first(btnText(hb[0])))?'following':'can-follow';
   const m=await followMenu();
   if(m){const st=menuItem(m,UNFOLLOW)?'following':'can-follow';await closeMenu();return st;}
   if(Date.now()>=until)return 'no-follow';
   await sleep(500);
  }
 };
 // a Page's Following button opens a "Follow settings" dialog: Unfollow is one of its choices, saved by a
 // button (Update) that is unavailable until the choice changes
 const unfollowChoice=()=>{for(const d of dialogs())if(F.visible(d)){const l=[...d.querySelectorAll('label')].find(l=>F.visible(l)&&UNFOLLOW.test(first(btnText(l))));const radio=l&&l.querySelector('input[type=radio]');if(radio)return {d,radio};}return null;};
 const chooseUnfollow=async({d,radio})=>{
  const buttons=()=>[...d.querySelectorAll('[role=button]')].filter(F.visible);
  const off=buttons().filter(b=>!F.enabled(b)).map(actionLabel);
  if(off.length!==1)return null;
  radio.click();
  return waitFor(()=>buttons().find(b=>F.enabled(b)&&actionLabel(b)===off[0]),3000,100);
 };
 // follow (on) or unfollow (!on), then read the state back; already there = nothing pressed
 let followAction=null;
 F.followPrepare=async on=>{
  followAction=null;
  const st=await F.followState();
  if(st!=='following'&&st!=='can-follow')return st;
  if((st==='following')===on)return st;
  const hb=followButtons()[0];
  if(hb&&on){followAction={button:hb,on};return 'ready';}
  else{
   // a header "Following" opens its own menu with Unfollow; otherwise the "…" menu holds the item
   let m;
   if(hb){
    F.press(hb);
    const opened=await waitFor(()=>{const m=openMenu();return menuItem(m,UNFOLLOW)?{m}:unfollowChoice();},8000,100);
    if(opened&&opened.radio){
     const save=await chooseUnfollow(opened);
     if(!save){await closeMenu();return 'no-item';}
     followAction={button:save,on,label:actionLabel(save)};return 'ready';
    }
    m=opened&&opened.m;
   }else m=await followMenu();
   const it=menuItem(m,on?FOLLOW:UNFOLLOW);
   if(!it){await closeMenu();return 'no-item';}
   followAction={button:it,on};return 'ready';
  }
 };
 // No awaits between validation and the relationship press: the caller checks cancellation first.
 F.followPress=()=>{
  const action=followAction;followAction=null;
  if(!action)return 'no-item';
  const {button,on,label}=action;
  if(!button.isConnected||!F.visible(button)||!F.enabled(button)||!(label?actionLabel(button)===label:(on?FOLLOW:UNFOLLOW).test(first(btnText(button)))))return 'no-item';
  F.press(button);return 'pressed';
 };
 F.followConfirm=async on=>{
  await sleep(1500);
  await closeMenu();
  const want=on?'following':'can-follow';
  let after='';
  for(let i=0;i<4&&after!==want;i++){if(i)await sleep(1000);after=await F.followState();}
  return after;
 }; const postButton=()=>{const bs=postButtons();return bs.length===1?bs[0]:null;};
 const nextButton=()=>{const d=F.composeDialog();const bs=d?actionControls(d).filter(b=>F.visible(b)&&NEXT.test(actionLabel(b))):[];return bs.length===1?bs[0]:null;};
 // Retained audience panes can put Done after Post; order is not action identity.
 F.composePrepare=async text=>{
  if(!F.composeDialog())return 'no composer';
  const post=await waitFor(()=>{
   const b=postButton();if(b&&F.enabled(b))return b;
   // Some accounts get Next, then a settings pane holding Post. Next publishes nothing,
   // but it can remove the editor, so this is the last chance to compare the draft.
   // ponytail: a settings pane's Post is found by the POST list only. Guessing among its
   // unlabelled toggles could press the wrong one; an unknown word fails and names the buttons.
   const n=!window.__fbComposer&&nextButton();
   if(n&&F.enabled(n)&&F.composeCheck(text)===true){
    const d=F.composeDialog();
    F.press(n,{valid:()=>n===nextButton()&&F.enabled(n)&&F.composeCheck(text)===true});
    window.__fbComposer=d;
   }
   return null;
  },60000,150);
  if(!post){
   const d=F.composeDialog();if(!d)return 'composer disappeared before Post became ready; nothing was posted';
   const bs=postButtons();
   const tb=d.querySelector('[role=textbox]');
   const reason=tb&&!clean(tb.innerText)&&!d.querySelector('img[src^="blob:"],img[src^="data:"],video')?'composer text is empty and no attachments were found':!bs.length?'Post button not found':bs.length>1?'multiple visible Post buttons found':'Post button is disabled';
   const progress=[...d.querySelectorAll('[role=progressbar]')].some(F.visible)?'; progress indicator visible':'';
   return reason+progress+composerState(d)+'; nothing was posted';
  }
  F.press(post,{events:['pointerover','mouseover'],valid:()=>post===postButton()&&F.enabled(post)});
  await sleep(0);
  if(post!==postButton()||!F.enabled(post))return 'post button changed; nothing was posted';
  window.__fbPostBtn=post;
  return true;
 };
 F.composePress=async text=>{
  const post=window.__fbPostBtn;if(!post||post!==postButton()||!F.enabled(post))return 'post button changed; nothing was posted';
  const checked=F.composeCheck(text);if(checked!==true)return checked;
  F.press(post,{events:['pointerdown','mousedown','pointerup','mouseup','click'],valid:()=>post===postButton()&&F.enabled(post)&&F.composeCheck(text)===true});
  const closed=await waitFor(()=>!F.composeDialog(),90000,200);
  return closed?true:'post dialog still open (upload slow?)'+composerState(dialogs().filter(F.visible).pop());
 };
 // ---- post-level actions (root = dialog showing the post, or main)
 const postRoot=()=>{for(const d of dialogs())if(d.querySelector('[data-ad-rendering-role=profile_name]'))return d;const m=main();return m&&m.querySelector('[data-ad-rendering-role=profile_name]')&&m;};
 F.postRoot=postRoot;
 F.postReady=async()=>{const r=await waitFor(postRoot,15000);if(r)await sleep(600);return !!r;};
 const MENU_RE={del:/Chuyển vào thùng rác|Move to trash|Move to Recycle|Xóa bài viết|Delete post|Supprimer|Déplacer vers la corbeille|Xóa|Удалить публикацию|Переместить в корзину|Kustuta postitus|Teisalda prügikasti/i};
 // ---- unfriend: in the menu of a friend's Friends button; Facebook asks once more before it removes anyone
 const UNFRIEND=/^(Unfriend|Hủy kết bạn|Retirer de la liste d.ami.*|Retirer|Als Freund\/?(in)? entfernen|Freund\/?(in)? entfernen|Eliminar de (mis )?amigos|Eliminar amigo|Rimuovi dagli amici|Ontvrienden|Vriend verwijderen|Usuń ze znajomych|Odebrat z přátel|Odstrániť z priateľov|Odobrať z priateľov|Desfazer amizade|Remover amizade|Arkadaşlarımdan çıkar|Arkadaşlıktan çıkar|Удалить из друзей|Удалить из списка друзей|Видалити з друзів|Ta bort som vän|Fjern som venn|Fjern som ven|Poista kavereista|Eemalda sõprade hulgast|Eemalda sõbralistist)$/i;
 const CONFIRM=/^(Confirm|Unfriend|Xác nhận|Hủy kết bạn|Confirmer|Bestätigen|Confirmar|Conferma|Bevestigen|Potwierdź|Potvrdit|Potvrdiť|Onayla|Подтвердить|Підтвердити|Bekräfta|Bekreft|Bekræft|Vahvista|Kinnita)$/i;
 F.unfriendPrepare=async()=>{
  const st=await waitFor(()=>{const s=F.friendState();return s!=='no-button'?s:null;},10000,200);
  if(st!=='friends')return st||'no-button';
  // a button pressed before the page is ready does nothing: press again while no menu opened
  for(let i=0;i<3;i++){
   const b=friendButton();
   if(b&&!openMenu())F.press(b);
   if(await waitFor(()=>menuItem(openMenu(),UNFRIEND),5000,100))return 'ready';
  }
  await closeMenu();return 'no-item';
 };
 F.unfriend=async()=>{
  const item=menuItem(openMenu(),UNFRIEND);if(!item)return 'no-item';
  const old=new Set(dialogs().filter(F.visible));
  F.press(item);
  const yes=await waitFor(()=>{for(const d of dialogs())if(F.visible(d)&&!old.has(d)){const bs=actionControls(d).filter(b=>F.visible(b)&&F.enabled(b)&&CONFIRM.test(actionLabel(b)));if(bs.length===1)return bs[0];}return null;},8000,100);
  if(!yes)return 'no-confirm';
  F.press(yes);
  // the header can be without a button while it is redrawn, or for good when this person takes no requests
  let since=0;
  const gone=await waitFor(()=>{const s=F.friendState();if(s==='can-add')return true;if(s!=='no-button'){since=0;return false;}since||=Date.now();return Date.now()-since>=2500;},12000,150);
  return gone?true:'unconfirmed';
 };
 // two steps so the caller can still abort before the irreversible click
 F.postDeleteOpen=async()=>{
  const r=postRoot();if(!r)return 'no post';
  const cards=F.postCards();const card=cards.find(c=>r.contains(c))||r;
  const act=[...card.querySelectorAll('[role=button][aria-haspopup]')].find(b=>b.getAttribute('aria-label'));
  if(!act)return 'no actions menu (not your post?)';
  act.click();
  const item=await waitFor(()=>[...document.querySelectorAll('[role=menuitem]')].find(i=>MENU_RE.del.test(clean(i.innerText))),5000);
  if(!item)return 'delete not available (not your post?)';
  window.__fbDeleteAct=act;
  item.click();
  const confirm=await waitFor(()=>{for(const d of dialogs()){const b=[...d.querySelectorAll('[role=button]')].find(b=>/^(Di chuyển|Move|Xóa|Delete|Supprimer|Déplacer|Remove|Удалить|Переместить|Kustuta|Teisalda)/i.test(clean(b.innerText)||b.getAttribute('aria-label')||''));if(b)return b;}return null;},6000);
  if(!confirm)return 'delete confirmation dialog not found';
  window.__fbDeleteConfirm=confirm;
  return true;
 };
 F.postDeleteConfirm=async()=>{
  const act=window.__fbDeleteAct,confirm=window.__fbDeleteConfirm;
  if(!act||!confirm)return 'nothing to confirm';
  F.press(confirm);
  // success = the post view that held the actions button is gone (dialog closed or page re-rendered)
  const gone=await waitFor(()=>!act.isConnected,10000,200);
  return gone?true:'delete not confirmed by facebook';
 };
 const REPLY_BOX=/^(Reply|Yanıtla|Trả lời|Répondre|Ответить|Odpovědět|Odpovedať|Vasta)(?!\p{L})/iu;
 // the post's own box: a reply box, in or beside a comment, would answer that comment instead
 const commentBox=()=>{const r=postRoot();return r&&[...r.querySelectorAll('[role=textbox][contenteditable=true]')].filter(b=>F.visible(b)&&!b.closest('[role=article]')&&!REPLY_BOX.test(b.getAttribute('aria-label')||'')).pop()||null;};
 F.commentFocus=async()=>{
  if(!postRoot())return 'no post';
  for(let i=0;i<4;i++){
   // Facebook draws the box 3 to 7 seconds after the post itself (live 2026-12-30)
   const tb=await waitFor(commentBox,15000,100);
   if(!tb)return 'no comment box on this post (comments can be turned off or limited); nothing was commented';
   if(clean(F.postText(tb)))return 'the comment box already holds text; nothing was commented';
   tb.scrollIntoView({block:'center'});tb.focus();
   // a page still loading can replace the box it has just drawn
   await sleep(300);
   if(tb.isConnected&&document.activeElement===tb)return true;
  }
  return 'the comment box does not take the cursor; nothing was commented';
 };
 // Letters and digits only: Facebook shortens links and draws emoji as pictures. Text without any compares as it is.
 const words=t=>{const s=clean(t).toLowerCase();return s.replace(/https?:\/\/(www\.)?/g,'').replace(/[^\p{L}\p{N}]/gu,'')||s.replace(/\s/g,'');};
 let sending=null;
 // Right before Enter: what the box holds, and the comments already there. `commentSent` is true once a NEW one says it.
 F.commentMark=()=>{
  const box=commentBox(),want=box&&document.activeElement===box?words(F.postText(box)):'';
  if(!want)return 'the comment box did not take the text; nothing was commented';
  sending={box,want,before:new Set(postRoot().querySelectorAll('[role=article][aria-label]'))};
  return true;
 };
 F.commentSent=()=>{
  const r=postRoot();if(!r||!sending)return false;
  const {box,want,before}=sending;
  // our submit empties the box; one still holding text means ours is pending or failed, so a matching
  // comment that appeared is somebody else's
  if(box.isConnected&&clean(F.postText(box)))return false;
  return [...r.querySelectorAll('[role=article][aria-label]')].some(a=>{
   // a comment still being posted has a temporary client id in its link
   if(before.has(a)||a.querySelector('a[href*="comment_id=client"]'))return false;
   // the whole text ("ok" must not match "this looks okay"); long text can be cut behind See more
   return [...a.querySelectorAll('[dir=auto]')].some(e=>{const said=words(F.postText(e));return said===want||want.length>40&&said.startsWith(want.slice(0,40));});
  });
 };
 F.likeInfo=async()=>{
  const m=await waitFor(()=>{const r=postRoot();return r&&r.querySelector('[data-ad-rendering-role=like_button]')},8000,100);
  if(!m)return null;
  const l=m.closest('[role=button]')||m;
  l.scrollIntoView({block:'center'});
  const rc=l.getBoundingClientRect();
  const label=l.getAttribute('aria-label')||'';
  return {x:rc.x+rc.width/2,y:rc.y+rc.height/2,label};
 };
 F.likePress=()=>{const r=postRoot();const m=r&&r.querySelector('[data-ad-rendering-role=like_button]');const l=m&&(m.closest('[role=button]')||m);if(!l)return false;F.press(l);return true;};
})();
(()=>{
 const F=window.__fb;
 // Tag every toolbar already on the page. The reaction picker is the
 // toolbar that APPEARS after the hover; page furniture (the comment
 // composer, comment rows) can hold as many buttons and must never be
 // mistaken for it, however long the picker takes to open.
 F.markToolbars=()=>{document.querySelectorAll('[role=toolbar]').forEach(t=>t.setAttribute('data-fb-seen','1'));return true};
 F.reactionPick=(idx,x,y)=>{
  const r=F.postRoot();if(!r)return null;
  const cands=[...document.querySelectorAll('[role=dialog] [role=toolbar],[role=toolbar]')]
   .filter(t=>!t.hasAttribute('data-fb-seen'))
   .map(tb=>({tb,items:[...tb.querySelectorAll('[role=button]')].filter(b=>b.getBoundingClientRect().width>10)}))
   .filter(c=>c.items.length>=6);
  if(!cands.length)return null;
  // The picker opens right at the Like button. Other toolbars on the page
  // (the comment composer, comment rows) can hold as many buttons and are
  // often later in the document — the old last-in-document pick clicked
  // those instead, some of the time. Nearest to the button wins.
  let chosen=cands[cands.length-1];
  if(typeof x==='number'&&typeof y==='number'){
   let best=Infinity;
   for(const c of cands){
    const rc=c.tb.getBoundingClientRect();
    const dx=Math.max(rc.left-x,0,x-rc.right),dy=Math.max(rc.top-y,0,y-rc.bottom);
    const d=dx*dx+dy*dy;
    if(d<=best){best=d;chosen=c}
   }
  }
  const it=chosen.items[idx];if(!it)return null;
  const rc=it.getBoundingClientRect();
  return {x:rc.x+rc.width/2,y:rc.y+rc.height/2,labels:chosen.items.map(b=>b.getAttribute('aria-label')||'')};
 };
})();
