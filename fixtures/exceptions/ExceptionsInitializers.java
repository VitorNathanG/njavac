class Part {
    static int count;

    static int next() throws java.io.IOException {
        count++;
        if (count == 5) {
            throw new java.io.IOException("part " + count);
        }
        return count;
    }
}

class Assembly {
    final int first = Part.next();
    final int second;

    {
        second = Part.next();
        if (second < first) {
            throw new IllegalStateException();
        }
    }

    Assembly() throws java.io.IOException {
        System.out.println("no argument " + first + " " + second);
    }

    Assembly(int a) throws Exception, Error {
        System.out.println(a + " " + first + " " + second);
        if (a == 0) {
            throw new Exception();
        }
    }
}

public class ExceptionsInitializers extends Assembly {
    ExceptionsInitializers() throws Exception {
        super(argument());
    }

    static int argument() throws Exception {
        return Part.count + 1;
    }

    public static void main(String[] args) throws Exception {
        new Assembly();
        new ExceptionsInitializers();
        new Assembly();
    }
}
