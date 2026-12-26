//! Dibuja la caja de música y el chibi con OpenGL, dentro de la ventana de egui.

use crate::modelo::{Imagen, Modelo};
use anyhow::{Result, anyhow};
use eframe::egui_glow;
use glam::{
    Mat4, Vec3,
    camera::rh::{proj, view},
};
use glow::HasContext;
use std::{path::Path, sync::Arc};

const VERTICES: &str = r#"#version 330
layout(location=0) in vec3 pos; layout(location=1) in vec3 nor; layout(location=2) in vec2 uv;
uniform mat4 mvp; uniform float inflar;
out vec2 v_uv; out vec3 v_nor;
void main(){ v_uv=uv; v_nor=nor; gl_Position=mvp*vec4(pos+nor*inflar,1.0); }"#;

const PIXELES: &str = r#"#version 330
in vec2 v_uv; in vec3 v_nor; out vec4 color;
uniform int modo; uniform sampler2D tex; uniform sampler2D tex2; uniform float tiempo; uniform float fuerza;
uniform vec4 tinte; uniform vec2 medida;
void main(){
  if(modo==0){ // textura tal cual
    vec4 c=texture(tex,v_uv)*tinte; if(c.a<0.02) discard; color=vec4(c.rgb*c.a,c.a);
  } else if(modo==1){ // cuerpo de la caja, con sus partes luminosas
    vec3 c=texture(tex,v_uv).rgb; vec3 e=texture(tex2,v_uv).rgb;
    color=vec4(c*tinte.rgb+e*fuerza,1.0);
  } else if(modo==2){ // tubos de luz
    vec3 base=texture(tex,v_uv).rgb; vec3 luz=texture(tex2,vec2(0.5,v_uv.y*1.0-tiempo*0.12)).rgb;
    float borde=0.62+0.38*abs(normalize(v_nor).z);
    color=vec4(mix(vec3(0.10,0.09,0.10),luz*borde+base*0.35,fuerza),1.0);
  } else if(modo==3){ // panel de leds
    vec2 leds=vec2(192.0,48.0); vec2 q=v_uv*leds; vec2 celda=floor(q);
    float punto=1.0-smoothstep(0.30,0.46,length(fract(q)-0.5));
    vec2 t=vec2(celda.x+0.5+floor(tiempo*22.0),celda.y+0.5)/medida;
    float on=texture(tex,t).r*fuerza;
    vec3 fondo=vec3(0.23,0.09,0.075);
    color=vec4(mix(fondo,mix(vec3(0.36,0.12,0.10),vec3(1.0,0.42,0.34),on),punto)+vec3(0.20,0.03,0.02)*on,1.0);
  } else if(modo==4){ // contorno
    vec4 c=texture(tex,v_uv); if(c.a<0.3) discard; color=vec4(c.rgb*c.rgb*0.45,1.0);
  } else if(modo==5){ // luz que se suma
    // 4 dibujos, uno debajo de otro
    vec4 c=texture(tex,v_uv+vec2(0.0,0.25*floor(tiempo*3.0))); color=vec4(c.rgb*c.a*fuerza,0.0);
  } else { // resplandor alrededor de los tubos
    vec3 luz=texture(tex2,vec2(0.5,v_uv.y-tiempo*0.12)).rgb;
    color=vec4(luz*fuerza*abs(normalize(v_nor).z),0.0);
  }
}"#;

/// Lo que se ve detrás de las ventanas: la propia caja, desenfocada y con algo de luz.
const VERTICES_FONDO: &str = r#"#version 330
out vec2 v_uv;
void main(){ v_uv=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2)); gl_Position=vec4(v_uv*2.0-1.0,0.0,1.0); }"#;

const PIXELES_FONDO: &str = r#"#version 330
in vec2 v_uv; out vec4 color; uniform sampler2D tex; uniform vec2 paso; uniform float nivel;
void main(){
  vec3 s=vec3(0.0); float total=0.0;
  for(int i=-2;i<=2;i++) for(int j=-2;j<=2;j++){
    float p=exp(-float(i*i+j*j)*0.35); s+=p*textureLod(tex,v_uv+vec2(i,j)*paso,nivel).rgb; total+=p;
  }
  color=vec4(mix(s/total,vec3(0.86,0.84,0.84),0.24),1.0);
}"#;

struct MallaGl {
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    n: i32,
}

/// Un modelo subido a la tarjeta gráfica.
pub struct ModeloGl {
    pub modelo: Arc<Modelo>,
    mallas: Vec<MallaGl>,
    texturas: Vec<glow::Texture>,
}

pub fn textura(gl: &glow::Context, ancho: u32, alto: u32, rgba: &[u8], suave: bool) -> Result<glow::Texture> {
    unsafe {
        let t = gl.create_texture().map_err(|e| anyhow!(e))?;
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            ancho as i32,
            alto as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(rgba)),
        );
        let (min, mag) = if suave { (glow::LINEAR_MIPMAP_LINEAR, glow::LINEAR) } else { (glow::NEAREST, glow::NEAREST) };
        if suave {
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, min as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, mag as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
        Ok(t)
    }
}

fn bytes(v: &[f32]) -> &[u8] {
    // Un f32 no tiene bits de relleno: verlo como bytes es siempre válido.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

impl ModeloGl {
    fn vacio(modelo: Arc<Modelo>) -> Self {
        Self { modelo, mallas: vec![], texturas: vec![] }
    }

    pub fn subir(gl: &glow::Context, modelo: Arc<Modelo>) -> Result<Self> {
        let mut m = Self::vacio(modelo);
        while !m.subir_algo(gl)? {}
        Ok(m)
    }

    /// Sube una textura, o todas las mallas; dice si ya está completo. Repartirlo en varios
    /// fotogramas evita que la imagen se congele al cambiar de personaje.
    fn subir_algo(&mut self, gl: &glow::Context) -> Result<bool> {
        if let Some(Imagen { ancho, alto, rgba, fuera, .. }) = self.modelo.imagenes.get(self.texturas.len()) {
            let puntos = std::mem::take(&mut *rgba.lock().unwrap());
            self.texturas.push(textura(gl, *ancho, *alto, &puntos, true)?);
            unsafe {
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, fuera[0] as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, fuera[1] as i32);
            }
            return Ok(false);
        }
        let modelo = &self.modelo;
        let quieto = modelo.postura(&[]);
        let mut v = Vec::new();
        for m in &modelo.mallas {
            modelo.vertices(m, &quieto, &mut v);
            unsafe {
                let vao = gl.create_vertex_array().map_err(|e| anyhow!(e))?;
                let vbo = gl.create_buffer().map_err(|e| anyhow!(e))?;
                let ebo = gl.create_buffer().map_err(|e| anyhow!(e))?;
                gl.bind_vertex_array(Some(vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&v), glow::DYNAMIC_DRAW);
                for (i, (n, desde)) in [(3, 0), (3, 12), (2, 24)].into_iter().enumerate() {
                    gl.enable_vertex_attrib_array(i as u32);
                    gl.vertex_attrib_pointer_f32(i as u32, n, glow::FLOAT, false, 32, desde);
                }
                let idx: Vec<u8> = m.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
                gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &idx, glow::STATIC_DRAW);
                gl.bind_vertex_array(None);
                self.mallas.push(MallaGl { vao, vbo, ebo, n: m.indices.len() as i32 });
            }
        }
        Ok(true)
    }

    pub fn mover(&self, gl: &glow::Context, global: &[Mat4]) {
        let mut v = Vec::new();
        for (m, g) in self.modelo.mallas.iter().zip(&self.mallas) {
            self.modelo.vertices(m, global, &mut v);
            unsafe {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.vbo));
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes(&v));
            }
        }
    }

    pub fn borrar(self, gl: &glow::Context) {
        unsafe {
            for m in self.mallas {
                gl.delete_vertex_array(m.vao);
                gl.delete_buffer(m.vbo);
                gl.delete_buffer(m.ebo);
            }
            for t in self.texturas {
                gl.delete_texture(t);
            }
        }
    }
}

/// Lo que cambia en cada fotograma.
#[derive(Clone, Default)]
pub struct Ambiente {
    pub tiempo: f32,
    /// 0 = apagada, 1 = encendida.
    pub encendido: f32,
    pub color_luz: usize,
    pub portada: Option<egui::TextureId>,
}

/// Dónde está cada parámetro del sombreador. Preguntarlo en cada dibujo obliga a la CPU a
/// esperar a la tarjeta gráfica.
struct Lugares {
    mvp: Lugar,
    inflar: Lugar,
    modo: Lugar,
    tex: Lugar,
    tex2: Lugar,
    tiempo: Lugar,
    fuerza: Lugar,
    tinte: Lugar,
    medida: Lugar,
}

type Lugar = Option<glow::UniformLocation>;

struct Desenfoque {
    prog: glow::Program,
    vao: glow::VertexArray,
    paso: Lugar,
    nivel: Lugar,
    copia: Option<(glow::Texture, [i32; 2])>,
}

pub struct Motor {
    prog: glow::Program,
    lugares: Lugares,
    desenfoque: Desenfoque,
    caja: ModeloGl,
    mini: ModeloGl,
    emision: glow::Texture,
    emision_mini: glow::Texture,
    luces: Vec<glow::Texture>,
    letrero: Option<(glow::Texture, [f32; 2])>,
    pub chibi: Option<ModeloGl>,
    subiendo: Option<ModeloGl>,
}

fn leer_png(gl: &glow::Context, ruta: &Path) -> Result<glow::Texture> {
    let i = image::open(ruta)?.to_rgba8();
    textura(gl, i.width(), i.height(), &i, true)
}

/// En pantallas de 120 Hz o más, un fotograma cada dos refrescos (o más): los bailes van a 30 por
/// segundo y no se nota, pero el ordenador trabaja la mitad. Devuelve cada cuántos refrescos.
pub fn ajustar_ritmo() -> i32 {
    use windows::Win32::Graphics::{Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW}, OpenGL::wglGetProcAddress};
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let hz = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut m) }.as_bool().then_some(m.dmDisplayFrequency as i32).unwrap_or(60);
    let cada = ((hz + 2) / 60).clamp(1, 4);
    // Es una extensión de OpenGL: puede no estar, y entonces se queda en uno por refresco.
    if let Some(f) = unsafe { wglGetProcAddress(windows::core::s!("wglSwapIntervalEXT")) } {
        let f: extern "system" fn(i32) -> i32 = unsafe { std::mem::transmute(f) };
        f(cada);
    }
    cada
}

fn programa(gl: &glow::Context, vertices: &str, pixeles: &str) -> Result<glow::Program> {
    unsafe {
        let prog = gl.create_program().map_err(|e| anyhow!(e))?;
        for (tipo, fuente) in [(glow::VERTEX_SHADER, vertices), (glow::FRAGMENT_SHADER, pixeles)] {
            let s = gl.create_shader(tipo).map_err(|e| anyhow!(e))?;
            gl.shader_source(s, fuente);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(anyhow!("sombreador: {}", gl.get_shader_info_log(s)));
            }
            gl.attach_shader(prog, s);
        }
        gl.link_program(prog);
        if !gl.get_program_link_status(prog) {
            return Err(anyhow!("sombreador: {}", gl.get_program_info_log(prog)));
        }
        Ok(prog)
    }
}

impl Motor {
    pub fn nuevo(gl: &glow::Context, carpeta: &Path) -> Result<Self> {
        let prog = programa(gl, VERTICES, PIXELES)?;
        let en = |n: &str| unsafe { gl.get_uniform_location(prog, n) };
        let lugares = Lugares {
            mvp: en("mvp"),
            inflar: en("inflar"),
            modo: en("modo"),
            tex: en("tex"),
            tex2: en("tex2"),
            tiempo: en("tiempo"),
            fuerza: en("fuerza"),
            tinte: en("tinte"),
            medida: en("medida"),
        };
        let desenfoque = unsafe {
            let prog = programa(gl, VERTICES_FONDO, PIXELES_FONDO)?;
            Desenfoque {
                prog,
                vao: gl.create_vertex_array().map_err(|e| anyhow!(e))?,
                paso: gl.get_uniform_location(prog, "paso"),
                nivel: gl.get_uniform_location(prog, "nivel"),
                copia: None,
            }
        };
        let mapas = carpeta.join("mapas");
        Ok(Self {
            prog,
            caja: ModeloGl::subir(gl, Arc::new(Modelo::cargar(&carpeta.join("caja.glb"))?))?,
            mini: ModeloGl::subir(gl, Arc::new(Modelo::cargar(&carpeta.join("mini.glb"))?))?,
            emision: leer_png(gl, &mapas.join("tex_env_home10001_add002_000_jukebox00_emi00.png"))?,
            emision_mini: leer_png(gl, &mapas.join("tex_env_home10001_add003_000_jukebox00_emi00.png"))?,
            luces: (0..6)
                .map(|i| leer_png(gl, &carpeta.join(format!("luces/{i}.png"))))
                .collect::<Result<_>>()?,
            letrero: None,
            chibi: None,
            subiendo: None,
            lugares,
            desenfoque,
        })
    }

    pub fn poner_letrero(&mut self, gl: &glow::Context, ancho: u32, alto: u32, rgba: &[u8]) {
        if let Some((t, _)) = self.letrero.take() {
            unsafe { gl.delete_texture(t) };
        }
        self.letrero = textura(gl, ancho, alto, rgba, false).ok().map(|t| (t, [ancho as f32, alto as f32]));
    }

    /// Prepara otro chibi; el de ahora sigue en su sitio hasta que esté entero.
    pub fn poner_chibi(&mut self, gl: &glow::Context, modelo: Arc<Modelo>) {
        if let Some(a_medias) = self.subiendo.replace(ModeloGl::vacio(modelo)) {
            a_medias.borrar(gl);
        }
    }

    /// Un paso de lo que esté pendiente; hay que llamarla en cada fotograma.
    pub fn avanzar(&mut self, gl: &glow::Context) -> Result<()> {
        let Some(mut m) = self.subiendo.take() else { return Ok(()) };
        match m.subir_algo(gl) {
            Ok(true) => {
                if let Some(viejo) = self.chibi.replace(m) {
                    viejo.borrar(gl);
                }
            }
            Ok(false) => self.subiendo = Some(m),
            Err(e) => {
                m.borrar(gl);
                return Err(e);
            }
        }
        Ok(())
    }

    /// Copia lo ya dibujado en la ventana y lo devuelve desenfocado, ocupándola entera.
    pub fn desenfocar(&mut self, gl: &glow::Context, ancho: i32, alto: i32, radio: f32) {
        let d = &mut self.desenfoque;
        if ancho <= 0 || alto <= 0 {
            return;
        }
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            if d.copia.is_none_or(|(_, m)| m != [ancho, alto]) {
                if let Some((t, _)) = d.copia.take() {
                    gl.delete_texture(t);
                }
                let Ok(t) = gl.create_texture() else { return };
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, ancho, alto, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                d.copia = Some((t, [ancho, alto]));
            }
            gl.bind_texture(glow::TEXTURE_2D, d.copia.map(|c| c.0));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, ancho, alto);
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.use_program(Some(d.prog));
            gl.uniform_2_f32(d.paso.as_ref(), radio / 2.0 / ancho as f32, radio / 2.0 / alto as f32);
            gl.uniform_1_f32(d.nivel.as_ref(), (radio / 2.0).max(1.0).log2());
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(Some(d.vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.enable(glow::BLEND);
        }
    }

    fn preparar(&self, gl: &glow::Context, tiempo: f32) {
        unsafe {
            gl.use_program(Some(self.prog));
            gl.clear_depth_f32(1.0);
            gl.depth_mask(true);
            gl.clear(glow::DEPTH_BUFFER_BIT); // egui ya limita el recorte a nuestra zona
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.uniform_1_i32(self.lugares.tex.as_ref(), 0);
            gl.uniform_1_i32(self.lugares.tex2.as_ref(), 1);
            gl.uniform_4_f32(self.lugares.tinte.as_ref(), 1.0, 1.0, 1.0, 1.0);
            gl.uniform_1_f32(self.lugares.tiempo.as_ref(), tiempo);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn malla(&self, gl: &glow::Context, m: &MallaGl, mvp: Mat4, modo: i32, t: Option<glow::Texture>, t2: Option<glow::Texture>, inflar: f32, fuerza: f32) {
        unsafe {
            gl.uniform_1_f32(self.lugares.inflar.as_ref(), inflar);
            gl.uniform_1_f32(self.lugares.fuerza.as_ref(), fuerza);
            gl.uniform_1_i32(self.lugares.modo.as_ref(), modo);
            gl.uniform_matrix_4_f32_slice(self.lugares.mvp.as_ref(), false, &mvp.to_cols_array());
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, t2);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, t);
            gl.bind_vertex_array(Some(m.vao));
            gl.draw_elements(glow::TRIANGLES, m.n, glow::UNSIGNED_INT, 0);
        }
    }

    fn terminar(&self, gl: &glow::Context) {
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(None);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.depth_mask(true);
        }
    }

    /// Las dos cajas tienen las mismas piezas; `mvp` dice dónde va.
    fn dibujar_caja(&self, gl: &glow::Context, c: &ModeloGl, emision: glow::Texture, mvp: Mat4, a: &Ambiente, portada: Option<glow::Texture>, brillo: f32) {
        let luz = self.luces[a.color_luz.min(self.luces.len() - 1)];
        let pulso = 0.75 + 0.25 * (a.tiempo * 3.0).sin();
        let nombre = |i: usize| c.modelo.nodos[c.modelo.mallas[i].nodo].nombre.as_str();
        let tex = |i: usize| c.modelo.mallas[i].imagen.map(|t| c.texturas[t]);
        for (i, m) in c.mallas.iter().enumerate() {
            match nombre(i) {
                "jukebox" => self.malla(gl, m, mvp, 1, tex(i), Some(emision), 0.0, a.encendido * pulso),
                "emissive" => self.malla(gl, m, mvp, 2, tex(i), Some(luz), 0.0, a.encendido),
                "jacket" => self.malla(gl, m, mvp, 0, portada.or(tex(i)), None, 0.0, 1.0),
                "musicname" => {
                    if let Some((t, [w, h])) = self.letrero {
                        unsafe { gl.uniform_2_f32(self.lugares.medida.as_ref(), w, h) };
                        self.malla(gl, m, mvp, 3, Some(t), None, 0.0, 0.25 + 0.75 * a.encendido);
                    }
                }
                _ => {}
            }
        }
        unsafe { gl.depth_mask(false) };
        for (i, m) in c.mallas.iter().enumerate() {
            match nombre(i) {
                "button_light" => self.malla(gl, m, mvp, 5, tex(i), None, 0.0, a.encendido * pulso),
                "emissive" => {
                    for k in 1..=4 {
                        self.malla(gl, m, mvp, 6, None, Some(luz), brillo * k as f32, 0.09 * a.encendido);
                    }
                }
                _ => {}
            }
        }
        unsafe { gl.depth_mask(true) };
    }

    /// El fondo. `alto_foto` es cuánto de la foto original (2000 px de alto) entra en la zona.
    pub fn fondo(&self, gl: &glow::Context, aspecto: f32, alto_foto: f32, a: &Ambiente) {
        self.preparar(gl, a.tiempo);
        // Medido sobre la foto: 2024 px por unidad en el plano de la carátula.
        let (centro, distancia) = (Vec3::new(-8.0006, 0.728, 16.861), 2.1);
        let campo = 2.0 * (alto_foto / 2.0 / 2024.0 / distancia).atan();
        let vista = view::look_at_mat4(centro - Vec3::Z * distancia, centro, Vec3::Y);
        let mvp = proj::opengl::perspective(campo, aspecto, 0.1, 20.0) * vista;
        self.dibujar_caja(gl, &self.caja, self.emision, mvp, a, None, 0.007);
        self.terminar(gl);
    }

    /// La caja pequeña y el chibi, dentro de la tarjeta blanca.
    /// `lente` recoloca la imagen cuando se pinta en un hueco más grande, para que nada quede cortado.
    pub fn baile(&self, painter: &egui_glow::Painter, aspecto: f32, a: &Ambiente, giro: f32, lente: Mat4) {
        let gl = painter.gl();
        self.preparar(gl, a.tiempo);
        let vista = view::look_at_mat4(Vec3::new(0.0, 0.85, 6.0), Vec3::new(0.0, 0.60, 0.0), Vec3::Y);
        let camara = lente * proj::opengl::perspective(2.0 * (0.72f32 / 6.0).atan(), aspecto, 0.5, 30.0) * vista;
        let mini = camara
            * Mat4::from_translation(Vec3::new(-0.33, 0.0, -0.35))
            * Mat4::from_rotation_y(0.32)
            * Mat4::from_scale(Vec3::splat(0.66));
        let portada = a.portada.and_then(|t| painter.texture(t));
        self.dibujar_caja(gl, &self.mini, self.emision_mini, mini, a, portada, 0.012);

        if let Some(c) = &self.chibi {
            let mvp = camara * Mat4::from_translation(Vec3::new(0.22, 0.0, 0.25)) * Mat4::from_rotation_y(giro);
            let tex = |i: usize| c.modelo.mallas[i].imagen.map(|t| c.texturas[t]);
            unsafe {
                gl.enable(glow::CULL_FACE);
                gl.cull_face(glow::FRONT);
            }
            for (i, m) in c.mallas.iter().enumerate().filter(|(i, _)| c.modelo.mallas[*i].con_piel()) {
                self.malla(gl, m, mvp, 4, tex(i), None, 0.0045, 1.0);
            }
            unsafe { gl.disable(glow::CULL_FACE) };
            for mezcla in [false, true] {
                unsafe { gl.depth_mask(!mezcla) };
                for (i, m) in c.mallas.iter().enumerate().filter(|(i, _)| c.modelo.mallas[*i].mezcla == mezcla) {
                    // Los ojos y la boca (lo que va sin piel) solo por delante: la boca lleva pegada otra
                    // cara del revés, de color piel, que la taparía. Los modelos de fuera pueden llevar un ojo en espejo.
                    let suelta = !c.modelo.mallas[i].con_piel() && c.modelo.nodos[c.modelo.mallas[i].nodo].nombre.starts_with("M_");
                    if suelta {
                        unsafe {
                            gl.enable(glow::CULL_FACE);
                            gl.cull_face(glow::BACK);
                        }
                    }
                    self.malla(gl, m, mvp, 0, tex(i), None, 0.0, 1.0);
                    if suelta {
                        unsafe { gl.disable(glow::CULL_FACE) };
                    }
                }
            }
        }
        self.terminar(gl);
    }
}
