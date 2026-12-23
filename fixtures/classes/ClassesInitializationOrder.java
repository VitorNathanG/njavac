class InitCreated {
    static int log = ClassesInitializationOrder.log("InitCreated");

    InitCreated(int x) {}
}

class InitCalled {
    static int log = ClassesInitializationOrder.log("InitCalled");

    static void call(int x) {}
}

class InitRead {
    static int log = ClassesInitializationOrder.log("InitRead");
}

class InitWritten {
    static int log = ClassesInitializationOrder.log("InitWritten");
    static int x;
}

class InitUpdated {
    static int log = ClassesInitializationOrder.log("InitUpdated");
    static int x;
}

class InitIncremented {
    static int log = ClassesInitializationOrder.log("InitIncremented");
    static int x;
}

class InitElement {
    static int log = ClassesInitializationOrder.log("InitElement");
    static int[] a = {1, 2, 3};
}

class InitArray {
    static int log = ClassesInitializationOrder.log("InitArray");
}

class InitConstant {
    static int log = ClassesInitializationOrder.log("InitConstant");
    static final int K = 8;
    static final String S = "constant";

    static InitConstant none() {
        return null;
    }
}

class InitNotConstant {
    static final int K;

    static {
        K = ClassesInitializationOrder.log("InitNotConstant");
    }
}

class InitFirst {
    static int value = InitSecond.value + 1;

    static {
        System.out.println("InitFirst " + value + " " + InitSecond.value);
    }
}

class InitSecond {
    static int value = InitFirst.value + 10;

    static {
        System.out.println("InitSecond " + value + " " + InitFirst.value);
    }
}

public class ClassesInitializationOrder {
    static {
        System.out.println("main class");
    }

    static int log(String name) {
        System.out.println("  " + name);
        return 1;
    }

    static InitConstant nothing() {
        System.out.println("  operand");
        return null;
    }

    public static void main(String[] args) {
        System.out.println("create");
        new InitCreated(log("argument"));
        System.out.println("call");
        InitCalled.call(log("argument"));
        System.out.println("read");
        System.out.println(InitRead.log);
        System.out.println("write");
        InitWritten.x = log("right side");
        System.out.println("update");
        InitUpdated.x += log("right side");
        System.out.println("increment");
        InitIncremented.x++;
        System.out.println("element");
        InitElement.a[log("index")] = log("right side");
        System.out.println("array");
        InitArray[] array = new InitArray[2];
        System.out.println(array.length + " " + (array[0] == null));
        System.out.println("constant");
        System.out.println(InitConstant.K + InitConstant.S);
        System.out.println(nothing().K);
        System.out.println("constant after a call");
        System.out.println(InitConstant.none().S);
        System.out.println("not a constant");
        System.out.println(InitNotConstant.K);
        System.out.println("cycle");
        System.out.println(InitFirst.value + " " + InitSecond.value);
    }
}
