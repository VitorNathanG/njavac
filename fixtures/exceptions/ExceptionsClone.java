public class ExceptionsClone implements Cloneable {
    int value = 4;

    public Object clone() throws CloneNotSupportedException {
        return super.clone();
    }

    protected void finalize() throws Throwable {
        super.finalize();
    }

    public static void main(String[] args) throws Throwable {
        ExceptionsClone original = new ExceptionsClone();
        ExceptionsClone copy = (ExceptionsClone) original.clone();
        original.value = 5;
        System.out.println(copy.value + " " + (copy == original));
        copy.finalize();
        new NoCopy().copy();
    }
}

class NoCopy {
    Object copy() throws CloneNotSupportedException {
        return clone();
    }
}
