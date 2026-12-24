// Recorrido completo de la app en Chromium, con datos inventados.
//   node e2e/flow.mjs [catalogo.json]      (requiere `cargo build -p haeven-server` y `npm run build`)
// Las capturas van a una carpeta temporal: el repositorio es público y no admite imágenes.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { chromium } from "playwright";
const root = path.resolve(import.meta.dirname, "../..");
const axeSrc = fs.readFileSync(path.join(root, "web/node_modules/axe-core/axe.min.js"), "utf8");
const B = "http://127.0.0.1:4610";
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "haeven-e2e-"));
const out = process.env.E2E_SHOTS || path.join(tmp, "shots");
fs.mkdirSync(out, { recursive: true });
const server = spawn(path.join(root, "target/debug/haeven-server"), {
  cwd: root,
  env: { ...process.env, HAEVEN_DATA: path.join(tmp, "data"), HAEVEN_ADDR: "127.0.0.1:4610" },
  stdio: "inherit",
});
const end = (code) => {
  server.kill();
  process.exit(code);
};
for (
  let i = 0;
  i < 50 &&
  !(await fetch(B + "/api/auth/start").then(
    () => 1,
    () => 0,
  ));
  i++
)
  await new Promise((r) => setTimeout(r, 100));
let current;
const log = (...a) => console.log(...a);
let bad = 0;
const check = (n, ok, x = "") => {
  if (!ok) bad++;
  log(ok ? "OK  " : "MAL ", n, x);
};
(async () => {
  const b = await chromium.launch();
  const ctx = async (w, h, mobile) => {
    const c = await b.newContext({
      viewport: { width: w, height: h },
      timezoneId: "Europe/Madrid",
      locale: "es-ES",
      hasTouch: mobile,
      isMobile: mobile,
      bypassCSP: false,
    });
    return c;
  };
  const errs = [];
  const watch = (p) => {
    p.on("console", (m) => m.type() === "error" && errs.push(m.text()));
    p.on("pageerror", (e) => errs.push("PAGE " + e.message));
  };
  const axe = async (p, n) => {
    const r = await p.evaluate(
      axeSrc +
        ';axe.run({runOnly:["wcag2a","wcag2aa","wcag21aa"]}).then(r=>r.violations.map(v=>v.id+": "+v.nodes.slice(0,3).map(n=>n.target+" "+(n.any[0]?.message||"")).join(" | ")))',
    );
    check("axe " + n, !r.length, r.join("\n     "));
    const o = (await p.evaluate(() => document.documentElement.scrollWidth)) - p.viewportSize().width;
    check("sin desborde " + n, o <= 0, o);
    const small = await p.evaluate(() =>
      [...document.querySelectorAll("button,a,input:not([hidden]),select")]
        .filter((e) => {
          const r = e.getBoundingClientRect();
          return r.width && r.height < 44 && !e.closest("[inert]");
        })
        .map(
          (e) =>
            (e.getAttribute("aria-label") || e.textContent || e.tagName).slice(0, 30) + " " + Math.round(e.getBoundingClientRect().height),
        ),
    );
    check("táctil ≥44 " + n, !small.length, small.join(", "));
  };
  const shot = (p, n, full) => p.screenshot({ path: `${out}/${n}.png`, fullPage: !!full });
  // --- PC: configuración
  const pc = await ctx(1440, 900, false);
  const d = await pc.newPage();
  watch(d);
  await d.goto(B);
  await d.getByLabel("Tu nombre").fill("Dani");
  await d.getByLabel("PIN de 6 números").fill("482915");
  await d.getByLabel("Repite el PIN").fill("482915");
  await axe(d, "configurar");
  await d.getByRole("button", { name: "Ya tengo una copia de seguridad" }).click();
  await d.getByLabel("Archivo de la copia").setInputFiles({ name: "x.hvbk", mimeType: "application/octet-stream", buffer: Buffer.from("esto no lo es ".repeat(9)) });
  await d.getByLabel("Frase de las copias").fill("cualquiera");
  await axe(d, "recuperar");
  await shot(d, "26-recuperar");
  await d.getByRole("button", { name: "Recuperar", exact: true }).click();
  await d.getByText("no es una copia", { exact: false }).first().waitFor();
  check("archivo malo se rechaza", (await d.getByRole("dialog").getByRole("alert").innerText()).includes("no es una copia"));
  await d.getByRole("button", { name: "Cerrar", exact: true }).click();
  await shot(d, "01-configurar");
  await d.getByRole("button", { name: "Continuar" }).click();
  const f = process.argv[2];
  if (f) await d.getByLabel("Archivo de servicios").setInputFiles(f);
  else await d.getByRole("button", { name: "Usar servicios de ejemplo" }).click();
  await d.getByText("Ya la he apuntado").waitFor();
  await d.waitForFunction(() => !document.body.innerText.includes("…"));
  await shot(d, "02-frase");
  await d.getByRole("switch").click();
  await d.getByRole("button", { name: "Empezar a usar" }).click();
  await d.getByText("No hay citas").waitFor();
  await axe(d, "vacío PC");
  await shot(d, "03-vacio-pc");
  // datos por API
  const api = (m, p, body) =>
    d.evaluate(
      async ([m, p, body]) => {
        const r = await fetch("/api" + p, {
          method: m,
          headers: { "x-haeven": "1", "content-type": "application/json" },
          body: body ? JSON.stringify(body) : undefined,
        });
        return r.status === 204 ? null : r.json();
      },
      [m, p, body],
    );
  const meta = await api("GET", "/meta");
  const S = meta.services;
  const mk = async (fn, ln, mins, svc, cons = { profile: true, photos: true, contact: true }) => {
    const c = (await api("POST", "/clients", { client: { firstName: fn, lastName: ln, phone: "600 000 000" }, consents: cons })).id;
    const a = (
      await api("POST", "/appointments", { clientId: c, startsAt: new Date(Date.now() + mins * 6e4).toISOString(), serviceId: svc })
    ).id;
    return { c, a };
  };
  const marc = await mk("Marc", "Ejemplo Prueba", 10, S[0].id);
  await mk("Jordi", "Inventado", 70, S[1].id);
  await mk("Maximiliano Alejandro", "de la Fuente-Etxebarria Montserrat y Compañía", 130, S[2].id, {});
  const x = await mk("Pau", "Muestra", -150, S[0].id);
  await api("POST", `/clients/${x.c}/visits`, {
    requestId: "semilla-001",
    serviceIds: [S[0].id],
    paymentMethod: "treatwell",
    appointmentId: x.a,
  });
  await api("POST", `/clients/${marc.c}/visits`, {
    requestId: "semilla-002",
    serviceIds: [S[1].id],
    paymentMethod: "treatwell",
    recipe: { lados: "1,5", degradado: "Medio", arriba: "Tijera", nuca: "Difuminada", barba: "A navaja" },
    cutNotes: "2 a los lados, tijera arriba. Barba perfilada a navaja.",
    nextTopic: "el viaje a Lisboa",
    traits: { bebida: ["Cortado"], conversacion: ["Le gusta hablar"], aficiones: ["Pádel", "Motor"], profesion: ["Electricista"] },
  });
  // --- Móvil
  const mo = await ctx(390, 844, true);
  const p = await mo.newPage();
  watch(p);
  p.setDefaultTimeout(6000);
  d.setDefaultTimeout(6000);
  current = p;
  await p.goto(B);
  await p.getByRole("button", { name: "5", exact: true }).waitFor();
  await axe(p, "PIN");
  await shot(p, "04-pin");
  for (const k of "482915") await p.getByRole("button", { name: k, exact: true }).click();
  await p.getByText("Siguiente").first().waitFor();
  await axe(p, "agenda");
  await shot(p, "05-agenda");
  // 3 toques
  await p.getByRole("link", { name: /Marc/ }).click();
  await p.getByRole("button", { name: "Cerrar visita" }).waitFor();
  await axe(p, "ficha");
  await shot(p, "06-ficha", true);
  await p.getByRole("button", { name: "Cerrar visita" }).click();
  await p.getByRole("heading", { name: "Servicio" }).waitFor();
  await p.waitForTimeout(150);
  const h = await p.evaluate(() => document.documentElement.scrollHeight);
  check("cerrar visita cabe en 844", h <= 844, h);
  await axe(p, "cerrar");
  await shot(p, "07-cerrar");
  check("servicio de la cita marcado", (await p.getByRole("button", { pressed: true }).count()) === 1);
  check("botón con total", await p.getByRole("button", { name: /Guardar visita · / }).isVisible());
  await p.getByRole("button", { name: /^Corte/, expanded: false }).last().click();
  await p.getByRole("button", { name: "Igual que la última vez" }).click();
  check("repetir receta", await p.getByRole("button", { name: "1,5", exact: true, pressed: true }).isVisible());
  await p.getByRole("button", { name: "2", exact: true }).click();
  check("repetir notas", (await p.getByLabel("Algo más sobre el corte").inputValue()).startsWith("2 a los"));
  await p.getByRole("button", { name: /^Preferencias/ }).click();
  await p.getByRole("button", { name: /^Pago/ }).click();
  await axe(p, "cerrar abierto");
  await shot(p, "08-cerrar-abierto", true);
  // aviso al salir
  await p.goBack();
  await p.getByRole("dialog", { name: "Hay cambios sin guardar" }).waitFor();
  await shot(p, "09-aviso");
  await p.getByRole("button", { name: "Seguir aquí" }).click();
  check("sigue lo escrito", (await p.getByLabel("Algo más sobre el corte").inputValue()).length > 5);
  // foto
  await p.getByRole("button", { name: /^Foto/ }).click();
  const jpg = await p.evaluate(() => {
    const c = document.createElement("canvas");
    c.width = 1200;
    c.height = 1600;
    const g = c.getContext("2d");
    const q = g.createLinearGradient(0, 0, 1200, 1600);
    q.addColorStop(0, "#6b5b45");
    q.addColorStop(1, "#26303a");
    g.fillStyle = q;
    g.fillRect(0, 0, 1200, 1600);
    return c.toDataURL("image/jpeg").split(",")[1];
  });
  await p.getByLabel("Elegir de la galería").setInputFiles({ name: "a.jpg", mimeType: "image/jpeg", buffer: Buffer.from(jpg, "base64") });
  await p.getByAltText("Foto 1").waitFor();
  // sesión caducada a mitad
  const ck = await mo.cookies();
  await mo.clearCookies();
  await p.getByRole("button", { name: /Guardar visita/ }).click();
  await p.getByText("Tu sesión ha terminado. Entra otra vez").waitFor();
  for (const k of "482915") await p.getByLabel(k, { exact: true }).click();
  await p.getByRole("button", { name: /Guardar visita/ }).waitFor();
  check(
    "sesión caducada no pierde datos",
    (await p.getByLabel("Algo más sobre el corte").inputValue()).length > 5 && (await p.getByAltText("Foto 1").isVisible()),
  );
  // falla la foto
  await p.route("**/photos", (r) => r.abort());
  await p.getByRole("button", { name: /Guardar visita/ }).click();
  await p.getByText("La visita está guardada, pero").waitFor();
  await shot(p, "10-foto-falla");
  await p.unroute("**/photos");
  await p.getByRole("button", { name: "Volver a subir la foto" }).click();
  await p.getByText("Visita guardada").waitFor();
  await p.getByAltText("Último corte").waitFor();
  await p.waitForTimeout(300);
  await shot(p, "11-ficha-foto");
  let v = await api("GET", "/clients/" + marc.c);
  check(
    "una sola visita nueva con foto",
    v.visitCount === 2 && v.photos.length === 1 && v.photos[0].visitId === v.visits[0].id,
    `${v.visitCount}/${v.photos.length}`,
  );
  check("cita cerrada", !v.openAppointment);
  check("receta guardada con lo cambiado", v.visits[0].recipe.lados === "2" && v.visits[0].recipe.degradado === "Medio", JSON.stringify(v.visits[0].recipe));
  // corte a pantalla completa y tema hablado
  await p.getByRole("button", { name: "Lo mismo que la última vez" }).click();
  await p.getByAltText("Último corte ampliado").waitFor();
  await p.waitForTimeout(200);
  await axe(p, "último corte");
  await shot(p, "23-ultimo-corte");
  await p.getByRole("button", { name: "Cerrar", exact: true }).click();
  await p.getByRole("button", { name: "Ya lo hemos hablado" }).click();
  await p.getByRole("button", { name: "Ya lo hemos hablado" }).waitFor({ state: "detached" });
  // corregir: pasa a estar incluida en su plan
  await p.getByRole("tab", { name: "Historial" }).click();
  await shot(p, "24-historial", true);
  await p.getByRole("button", { name: /^Corregir la visita/ }).first().click();
  await p.getByRole("button", { name: /^Pago/ }).click();
  for (const s of await p.getByRole("combobox").filter({ hasText: "Incluido en su plan" }).all()) await s.selectOption("subscription");
  await axe(p, "corregir");
  await shot(p, "25-corregir", true);
  check("incluido suma 0 y no pide pago", (await p.getByRole("button", { name: /Guardar cambios · 0/ }).isVisible()) && (await p.getByLabel("¿Cómo ha pagado?").count()) === 0);
  await p.getByRole("button", { name: /Guardar cambios/ }).click();
  await p.getByText("Visita corregida").waitFor();
  v = await api("GET", "/clients/" + marc.c);
  check("corrección guardada", v.visits[0].totalCents === 0 && v.visits[0].edited && v.visits[0].recipe.lados === "2" && v.photos.length === 1);
  await p.getByRole("tab", { name: "Fotos" }).click();
  await p.getByRole("button", { name: /Ver foto/ }).click();
  await p.getByRole("button", { name: "Borrar foto" }).click();
  await p.getByRole("button", { name: "Deshacer" }).click();
  check("deshacer foto", (await p.getByRole("button", { name: /Ver foto/ }).count()) === 1);
  for (const t of ["Historial", "Datos", "Preferencias"]) {
    await p.getByRole("tab", { name: t }).click();
    await axe(p, "pestaña " + t);
  }
  await p.getByRole("tab", { name: "Datos" }).click();
  await shot(p, "12-datos", true);
  // nuevo cliente con errores
  await p.goto(B + "/#/nuevo?cita=1");
  await p.getByLabel("Teléfono").fill("abc");
  await p.getByRole("button", { name: "Guardar cliente y cita" }).click();
  await axe(p, "nuevo con errores");
  await shot(p, "13-nuevo-errores", true);
  await p.getByLabel("Nombre").fill("Nuria");
  await p.getByLabel("Teléfono").fill("611 222 333");
  await p.getByRole("button", { name: "Guardar cliente y cita" }).click();
  await p.getByRole("link", { name: /Nuria/ }).waitFor();
  check("alta con cita", true);
  await p.goto(B + "/#/ajustes");
  await p.getByText("Registro de actividad").waitFor();
  await p.waitForTimeout(300);
  await axe(p, "ajustes");
  await shot(p, "14-ajustes", true);
  // 360 px, texto largo sin permisos
  await p.setViewportSize({ width: 360, height: 740 });
  await p.goto(B + "/#/hoy");
  await p
    .getByText(/Maximiliano/)
    .first()
    .waitFor();
  await axe(p, "agenda 360");
  await shot(p, "15-agenda-360", true);
  await p.getByRole("link", { name: /Maximiliano/ }).click();
  await p.getByRole("button", { name: "Cerrar visita" }).waitFor();
  await axe(p, "ficha 360");
  await shot(p, "16-ficha-360");
  await p.getByRole("button", { name: "Cerrar visita" }).click();
  await p.getByRole("button", { name: /^Foto/ }).click();
  await axe(p, "cerrar 360");
  await shot(p, "17-cerrar-360", true);
  // móvil, QR y bloqueo en el PC
  await d.goto(B + "/#/ajustes");
  // Correo de Treatwell: contraseña equivocada contra el servidor real y buzón conectado simulado.
  await d.getByRole("button", { name: "Conectar el correo" }).click();
  await d.getByLabel("Dirección de Gmail").fill("citas@gmail.com");
  await d.getByLabel("Contraseña de aplicación").fill("mi contraseña normal");
  await d.getByRole("button", { name: "Conectar", exact: true }).click();
  await d.getByText("son 16 letras").waitFor();
  await axe(d, "conectar correo");
  await shot(d, "28-conectar-correo");
  await d.getByRole("button", { name: "Cerrar", exact: true }).click();
  const box = { address: "citas@gmail.com", lastOk: new Date().toISOString(), error: null, lastMail: new Date().toISOString(), received: 4, rejected: 1, rejectedSigners: ["ejemplo.com"] };
  const fakeMail = (r) => r.fulfill({ json: { mailbox: box } });
  await d.route("**/api/mail", fakeMail);
  await d.reload();
  await d.getByText("Último correo de Treatwell").waitFor();
  await axe(d, "correo conectado");
  await shot(d, "29-correo", true);
  await d.unroute("**/api/mail", fakeMail);
  // El PC de pruebas puede no tener red privada: se añade una dirección para ver el código.
  await d.route("**/api/device", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    if (!j.links.length) j.links = [{ url: "http://192.168.1.10:4610", size: 21, path: "M0 0h7v7h-7z" }];
    await r.fulfill({ response: res, json: { ...j, desktop: { autostart: true, notices: true } } });
  });
  await d.getByRole("switch", { name: "Permitir móviles de esta red WiFi" }).click();
  await d.getByRole("img", { name: /Código QR/ }).waitFor();
  await d.waitForTimeout(300);
  await axe(d, "PC móvil");
  await shot(d, "27-pc-movil", true);
  // Contexto aparte: el reloj simulado afecta a todas sus páginas.
  const pc2 = await ctx(1440, 900, false);
  await pc2.addCookies(await pc.cookies());
  const lock = await pc2.newPage();
  watch(lock);
  await lock.clock.install();
  await lock.goto(B + "/#/ajustes");
  await lock.getByText("Registro de actividad").waitFor();
  await lock.clock.runFor(9 * 60_000);
  check("a los 9 minutos sigue abierta", (await lock.getByText("Tu sesión ha terminado").count()) === 0);
  await lock.clock.runFor(90_000);
  await lock.getByText("Tu sesión ha terminado").waitFor();
  await d.waitForTimeout(200);
  check("bloqueo cierra la sesión en el servidor", (await d.evaluate(() => fetch("/api/auth/me").then((r) => r.status))) === 401);
  await pc2.close();
  check("vuelve a entrar", (await d.evaluate(() => fetch("/api/auth/start").then((r) => r.json()).then((s) => fetch("/api/auth/login", { method: "POST", headers: { "x-haeven": "1", "content-type": "application/json" }, body: JSON.stringify({ userId: s.users[0].id, pin: "482915" }) })).then((r) => r.status))) === 200);
  // barbero
  await api("POST", "/users", { name: "Ana", pin: "739164" });
  const bc = await ctx(390, 844, true);
  const a = await bc.newPage();
  watch(a);
  a.setDefaultTimeout(6000);
  await a.goto(B);
  await a.getByRole("button", { name: "Ana" }).click();
  for (const k of "739164") await a.getByRole("button", { name: k, exact: true }).click();
  await a.getByRole("link", { name: /Jordi/ }).waitFor();
  check("barbero sin menú de clientes ni ajustes", (await a.getByRole("link", { name: /Clientes|Ajustes/ }).count()) === 0);
  await axe(a, "agenda barbero");
  await a.goto(B + "/#/ajustes");
  await a.waitForTimeout(200);
  check("barbero no abre ajustes", (await a.getByText("Copias de seguridad").count()) === 0);
  await a.goto(B + "/#/hoy");
  await a.getByRole("link", { name: /Jordi/ }).click();
  await a.getByRole("tab", { name: "Datos" }).click();
  check("barbero sin borrar ni descargar", (await a.getByText(/Borrar cliente|Descargar todo/).count()) === 0);
  await a.getByRole("switch", { name: "Hacerle fotos del corte" }).click();
  await a.getByRole("button", { name: "Retirar permiso" }).click();
  await a.getByText("Lo revisará el responsable").waitFor();
  await shot(a, "21-barbero-datos", true);
  await p.goto(B + "/#/clientes");
  await p.getByText("Pide borrar datos").waitFor();
  await axe(p, "clientes");
  await shot(p, "22-clientes");
  // «No vino» se puede deshacer
  await p.goto(B + "/#/hoy");
  await p.getByRole("link", { name: /Nuria/ }).click();
  await p.getByRole("button", { name: "Opciones de cita" }).click();
  await p.getByRole("button", { name: "No ha venido" }).click();
  await p.getByRole("link", { name: /Nuria.*No vino/s }).click();
  await p.getByRole("button", { name: "Sí ha venido" }).click();
  await p.getByRole("button", { name: "Cerrar visita" }).waitFor();
  // la visita se atribuye al barbero de la cita, aunque la cierre el responsable
  await p.goto(B + "/#/clientes");
  await p.getByRole("link", { name: /Nuria/ }).click();
  await p.getByRole("button", { name: "Opciones de cita" }).click();
  await p.getByRole("button", { name: "Darle otra cita" }).click();
  await p.getByLabel("¿Quién lo atiende?").selectOption({ label: "Ana" });
  await p.waitForTimeout(400);
  await axe(p, "nueva cita");
  await p.getByRole("button", { name: "Guardar cita" }).click();
  await p.getByText("Cita guardada").waitFor();
  await p.goto(B + "/#/hoy");
  await p.getByRole("link", { name: /Nuria.*Ana/s }).click();
  await p.getByRole("button", { name: "Cerrar visita" }).click();
  await p.getByRole("heading", { name: "Servicio" }).waitFor();
  check("barbero de la cita elegido", await p.getByRole("button", { name: /Barbero e importe.*Ana/ }).isVisible());
  // PC
  await d.goto(B + "/#/hoy");
  await d.reload();
  await d.getByRole("link", { name: /Marc/ }).click();
  await d.getByRole("button", { name: "Registrar visita" }).waitFor();
  await d.waitForTimeout(400);
  await axe(d, "PC ficha");
  await shot(d, "18-pc-ficha");
  await d.getByRole("link", { name: /Jordi/ }).click();
  await d.getByRole("button", { name: "Cerrar visita" }).click();
  await d.getByRole("heading", { name: "Servicio" }).waitFor();
  await axe(d, "PC cerrar");
  await shot(d, "19-pc-cerrar");
  await d.getByRole("button", { name: "Ver todos los servicios" }).click();
  await axe(d, "PC todos");
  await shot(d, "20-pc-servicios");
  const expected = /401 \(Unauthorized\)|422 \(Unprocessable|ERR_FAILED/;
  check(
    "consola sin errores inesperados",
    errs.every((e) => expected.test(e)),
    errs.filter((e) => !expected.test(e)).join(" | "),
  );
  log(bad ? `${bad} FALLOS` : "TODO OK");
  await b.close();
  end(bad ? 1 : 0);
})().catch(async (e) => {
  console.error("ROTO", e.message);
  await current?.screenshot({ path: out + "/roto.png" }).catch(() => {});
  end(1);
});
