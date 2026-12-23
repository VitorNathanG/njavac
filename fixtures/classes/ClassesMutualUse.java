class ClassesMutualLeft {
    static int count = 3;
    int value = 1;
    String name = "left";
    ClassesMutualRight other;

    static boolean even(int n) {
        return n == 0 ? true : ClassesMutualRight.odd(n - 1);
    }

    ClassesMutualLeft connect(int value) {
        other = new ClassesMutualRight(this, value);
        return this;
    }

    int total() {
        return value + other.scaled(value);
    }

    public String toString() {
        return name + value + other;
    }
}

public class ClassesMutualUse {
    static long value = 100;

    static ClassesMutualRight log(ClassesMutualRight right) {
        System.out.print("log ");
        return right;
    }

    public static void main(String[] args) {
        ClassesMutualLeft left = new ClassesMutualLeft().connect(5);
        ClassesMutualRight right = left.other;
        System.out.println(left);
        System.out.println(left.total() + " " + right.scaled(value));

        left.value = 7;
        left.value += 3;
        left.value++;
        right.value -= 0.5;
        System.out.println(left.value++ + " " + --right.value + " " + right.back.value);
        right.back.other.back.name = "renamed";
        left.name += "!";
        System.out.println(left.name + (right.back == left) + right.name);

        ClassesMutualRight.count = ClassesMutualLeft.count + 1;
        ClassesMutualLeft.count *= 2;
        ClassesMutualLeft.count--;
        System.out.println(ClassesMutualLeft.count + " " + ClassesMutualRight.count + " " + value);
        System.out.println(ClassesMutualLeft.even(10) + " " + ClassesMutualRight.odd(10));
        System.out.println(log(right).count + " " + log(null).odd(3));
        log(null).count += 2;
        System.out.println(log(right).count++ + " " + ClassesMutualRight.count);
        System.out.println(right.back.connect(9).other.value + " " + right.value);
    }
}

class ClassesMutualRight {
    char name = 'r';
    static long count;
    double value;
    final ClassesMutualLeft back;

    ClassesMutualRight(ClassesMutualLeft back, int value) {
        this.back = back;
        this.value = value + ClassesMutualUse.value;
    }

    static boolean odd(int n) {
        return n == 0 ? false : ClassesMutualLeft.even(n - 1);
    }

    int scaled(int factor) {
        return factor * back.value * 2;
    }

    double scaled(double factor) {
        return factor * value;
    }

    public String toString() {
        return name + "ight" + value + "/" + back.name;
    }
}
