package io.github.pochemuaugust.rustmap3d.client.render;

import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import org.joml.Matrix3f;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import org.lwjgl.opengl.GL11C;
import org.lwjgl.opengl.GL20C;

/**
 * OpenGL 3.2+ Core ({@code #version 150 core}) shader program for rendering 3D terrain chunks and
 * the directional player marker.
 */
@Environment(EnvType.CLIENT)
public final class MapShaderProgram implements AutoCloseable {
    private static final String VERTEX_GLSL = """
            #version 150 core

            in vec3 a_Pos;
            in vec3 a_Normal;
            in vec4 a_Color;

            uniform mat4 u_ViewProj;
            uniform vec3 u_ModelOffset;
            uniform mat3 u_ModelTransform;

            out vec4 v_Color;
            out vec3 v_WorldNormal;
            out float v_CamDist;

            void main() {
                vec3 transformed = (u_ModelTransform * a_Pos) + u_ModelOffset;
                gl_Position = u_ViewProj * vec4(transformed, 1.0);
                v_Color = a_Color;
                v_WorldNormal = normalize(u_ModelTransform * a_Normal);
                v_CamDist = length(transformed);
            }
            """;

    private static final String FRAGMENT_GLSL = """
            #version 150 core

            in vec4 v_Color;
            in vec3 v_WorldNormal;
            in float v_CamDist;

            uniform vec3 u_SunDir;
            uniform vec3 u_FogColor;
            uniform float u_FogStart;
            uniform float u_FogEnd;
            uniform float u_UnlitBoost;

            out vec4 fragColor;

            void main() {
                vec3 n = normalize(v_WorldNormal);
                float ndotl = max(dot(n, u_SunDir), 0.0);
                float hemisphere = mix(0.32, 0.54, n.y * 0.5 + 0.5);
                float lighting = min(1.15, hemisphere + ndotl * 0.56 + u_UnlitBoost);
                vec3 litRgb = v_Color.rgb * lighting;

                float fogFactor = clamp((v_CamDist - u_FogStart) / max(1.0, u_FogEnd - u_FogStart), 0.0, 0.72);
                vec3 finalRgb = mix(litRgb, u_FogColor, fogFactor);
                fragColor = vec4(finalRgb, v_Color.a);
            }
            """;

    private int programId;
    private final int locViewProj;
    private final int locModelOffset;
    private final int locModelTransform;
    private final int locSunDir;
    private final int locFogColor;
    private final int locFogStart;
    private final int locFogEnd;
    private final int locUnlitBoost;

    private final float[] mat4Buf = new float[16];
    private final float[] mat3Buf = new float[9];

    public MapShaderProgram() {
        int vert = compileShader(GL20C.GL_VERTEX_SHADER, VERTEX_GLSL);
        int frag = compileShader(GL20C.GL_FRAGMENT_SHADER, FRAGMENT_GLSL);
        int prog = GL20C.glCreateProgram();
        try {
            GL20C.glAttachShader(prog, vert);
            GL20C.glAttachShader(prog, frag);
            GL20C.glBindAttribLocation(prog, LwjglGlMeshBackend.ATTR_POS, "a_Pos");
            GL20C.glBindAttribLocation(prog, LwjglGlMeshBackend.ATTR_NORMAL, "a_Normal");
            GL20C.glBindAttribLocation(prog, LwjglGlMeshBackend.ATTR_COLOR, "a_Color");
            GL20C.glLinkProgram(prog);
            if (GL20C.glGetProgrami(prog, GL20C.GL_LINK_STATUS) == GL11C.GL_FALSE) {
                String log = GL20C.glGetProgramInfoLog(prog);
                GL20C.glDeleteProgram(prog);
                throw new IllegalStateException("Failed to link RustMap3D GLSL program: " + log);
            }
            GL20C.glDetachShader(prog, vert);
            GL20C.glDetachShader(prog, frag);
        } finally {
            GL20C.glDeleteShader(vert);
            GL20C.glDeleteShader(frag);
        }

        this.programId = prog;
        this.locViewProj = GL20C.glGetUniformLocation(prog, "u_ViewProj");
        this.locModelOffset = GL20C.glGetUniformLocation(prog, "u_ModelOffset");
        this.locModelTransform = GL20C.glGetUniformLocation(prog, "u_ModelTransform");
        this.locSunDir = GL20C.glGetUniformLocation(prog, "u_SunDir");
        this.locFogColor = GL20C.glGetUniformLocation(prog, "u_FogColor");
        this.locFogStart = GL20C.glGetUniformLocation(prog, "u_FogStart");
        this.locFogEnd = GL20C.glGetUniformLocation(prog, "u_FogEnd");
        this.locUnlitBoost = GL20C.glGetUniformLocation(prog, "u_UnlitBoost");
    }

    public void bind() {
        GL20C.glUseProgram(this.programId);
    }

    public void setViewProj(Matrix4f matrix) {
        matrix.get(this.mat4Buf);
        GL20C.glUniformMatrix4fv(this.locViewProj, false, this.mat4Buf);
    }

    public void setModelOffset(Vector3f offset) {
        GL20C.glUniform3f(this.locModelOffset, offset.x, offset.y, offset.z);
    }

    public void setModelTransform(Matrix3f transform) {
        transform.get(this.mat3Buf);
        GL20C.glUniformMatrix3fv(this.locModelTransform, false, this.mat3Buf);
    }

    public void setLightingAndFog(
            float sunX,
            float sunY,
            float sunZ,
            float fogR,
            float fogG,
            float fogB,
            float fogStart,
            float fogEnd
    ) {
        float invLen = (float) (1.0 / Math.max(1.0e-5, Math.sqrt(sunX * sunX + sunY * sunY + sunZ * sunZ)));
        GL20C.glUniform3f(this.locSunDir, sunX * invLen, sunY * invLen, sunZ * invLen);
        GL20C.glUniform3f(this.locFogColor, fogR, fogG, fogB);
        GL20C.glUniform1f(this.locFogStart, fogStart);
        GL20C.glUniform1f(this.locFogEnd, fogEnd);
    }

    public void setUnlitBoost(float boost) {
        GL20C.glUniform1f(this.locUnlitBoost, boost);
    }

    @Override
    public void close() {
        if (this.programId != 0) {
            GL20C.glDeleteProgram(this.programId);
            this.programId = 0;
        }
    }

    private static int compileShader(int type, String source) {
        int id = GL20C.glCreateShader(type);
        GL20C.glShaderSource(id, source);
        GL20C.glCompileShader(id);
        if (GL20C.glGetShaderi(id, GL20C.GL_COMPILE_STATUS) == GL11C.GL_FALSE) {
            String log = GL20C.glGetShaderInfoLog(id);
            GL20C.glDeleteShader(id);
            throw new IllegalStateException("Failed to compile RustMap3D GLSL shader: " + log);
        }
        return id;
    }
}
