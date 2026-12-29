import java.io.IOException;
import java.nio.file.Path;
import java.util.HashSet;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;
import java.nio.file.Files;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.commons.ClassRemapper;
import org.objectweb.asm.commons.Remapper;

public class ResourceNames extends Remapper {
    @Override
    public String map(String name) {
        if (name.equals("androidx/interpolator/view/animation/FastOutExtraSlowInInterpolator")) {
            return "com/ardia/android/ChromiumEmphasizedInterpolator";
        }
        int resource = name.lastIndexOf("/R$");
        if (resource < 0 || !name.startsWith("org/chromium/")) return name;
        return "com/ardia/chromium" + name.substring(resource);
    }

    public static void main(String[] args) throws IOException {
        var mapper = new ResourceNames();
        Set<String> seen = new HashSet<>();
        try (var out = new ZipOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            for (int i = 1; i < args.length; i++) {
                try (var source = new ZipFile(args[i])) {
                    for (var entries = source.entries(); entries.hasMoreElements();) {
                        var entry = entries.nextElement();
                        String name = entry.getName();
                        if (!name.endsWith(".class") || name.contains("/R$") || name.endsWith("/R.class")) continue;
                        if (!name.startsWith("org/chromium/") && !name.startsWith("org/jni_zero/")
                                && !name.startsWith("com/google/protobuf/") && !name.startsWith("J/")) continue;
                        if (!seen.add(name)) throw new IOException("Duplicate class " + name);
                        var reader = new ClassReader(source.getInputStream(entry));
                        var writer = new ClassWriter(0);
                        reader.accept(new ClassRemapper(writer, mapper), 0);
                        out.putNextEntry(new ZipEntry(name));
                        out.write(writer.toByteArray());
                        out.closeEntry();
                    }
                }
            }
        }
    }
}
