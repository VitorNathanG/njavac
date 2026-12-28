package thrown;

import java.io.FileNotFoundException;
import java.io.IOException;

public class Sources {
    public interface Throwing<X extends Exception> {
        void run() throws X;
    }

    public interface AlsoThrowing<X extends Exception> {
        void run() throws X;
    }

    public interface Reading {
        void run() throws IOException;
    }

    public interface Both<X extends Exception> extends Throwing<X>, Reading {
    }

    public interface Same<X extends Exception> extends Throwing<X>, AlsoThrowing<X> {
    }

    public interface Two<X extends Exception, Y extends Exception> extends Throwing<X>, AlsoThrowing<Y> {
    }

    private static class Quiet implements Both<RuntimeException> {
        @Override
        public void run() {
            System.out.println("quiet");
        }
    }

    private static class Failing implements Both<IOException>, Same<IOException> {
        @Override
        public void run() throws IOException {
            throw new FileNotFoundException("failing");
        }
    }

    private static class Silent implements Two<IllegalStateException, FileNotFoundException> {
        @Override
        public void run() {
            System.out.println("silent");
        }
    }

    public static Both<?> any() {
        return new Quiet();
    }

    public static Both<? extends IOException> io() {
        return new Failing();
    }

    public static Both<? super IOException> above() {
        return new Failing();
    }

    public static Throwing<? super IOException> lower() {
        return new Failing();
    }

    public static Same<? extends IOException> same() {
        return new Failing();
    }

    public static Two<?, ?> two() {
        return new Silent();
    }
}
