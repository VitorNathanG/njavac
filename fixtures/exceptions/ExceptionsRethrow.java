import java.io.FileNotFoundException;
import java.io.IOException;

public class ExceptionsRethrow {
    static void read(int kind) throws IOException {
        if (kind == 0) {
            throw new FileNotFoundException("missing");
        }
        if (kind == 1) {
            throw new IOException("broken");
        }
        if (kind == 2) {
            throw new IllegalStateException("closed");
        }
        System.out.println("read " + kind);
    }

    static void precise(int kind) throws IOException {
        try {
            read(kind);
        } catch (Exception e) {
            System.out.println("pass on " + e.getMessage());
            throw e;
        }
    }

    static void alternatives(int kind) throws IOException {
        try {
            precise(kind);
        } catch (FileNotFoundException | IllegalStateException e) {
            System.out.println("first " + e);
            throw (e);
        } catch (IOException e) {
            System.out.println("second " + e);
            throw new IOException("wrapped", e);
        }
    }

    static void nested(int kind) {
        try {
            try {
                alternatives(kind);
            } catch (RuntimeException e) {
                System.out.println("inner " + e);
                throw new Error(e);
            }
            System.out.println("no exception");
        } catch (IOException e) {
            Throwable cause = e.getCause();
            System.out.println("outer " + e + " " + (cause == null ? "none" : cause.getMessage()));
        } catch (Error e) {
            System.out.println("error " + e.getCause().getMessage());
        }
    }

    static String inside() {
        try {
            throw new IOException("a");
        } catch (IOException a) {
            try {
                throw a;
            } catch (IOException b) {
                return (a == b) + b.getMessage();
            }
        }
    }

    public static void main(String[] args) {
        for (int kind = 0; kind < 4; kind++) {
            nested(kind);
        }
        System.out.println(inside());
    }
}
