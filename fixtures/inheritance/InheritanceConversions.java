public class InheritanceConversions {
    static String pick(Animal animal) {
        return "animal ";
    }

    static String pick(Dog dog) {
        return "dog ";
    }

    static String pick(Object object) {
        return "object ";
    }

    static String pickAll(Animal[] animals) {
        return "animals ";
    }

    static String pickAll(Object[] objects) {
        return "objects ";
    }

    public static void main(String[] args) {
        boolean yes = args.length == 0;
        Dog dog = new Dog();
        Cat cat = new Cat();
        System.out.println(pick(dog) + pick(cat) + pick(new Puppy()) + pick(yes ? dog : cat));
        System.out.println((yes ? dog : cat).sound() + (yes ? new Puppy() : dog).sound());
        System.out.println(pick(yes ? cat : "text") + pick(yes ? null : cat));
        Animal[] pack = yes ? new Dog[] {dog, new Puppy()} : new Cat[1];
        System.out.println(pickAll(pack) + pickAll(new Puppy[0]) + pickAll(new String[0]));
        System.out.println((yes ? new Dog[1][2] : new Cat[1][])[0].length);
        Animal last = yes ? cat : dog;
        String sounds = "";
        for (int i = 0; i < 5; i++) {
            if (i % 2 == 0) {
                Puppy puppy = new Puppy();
                last = puppy;
            } else {
                last = i == 1 ? pack[0] : cat;
            }
            sounds += last.sound() + (last instanceof Dog) + (last instanceof Puppy) + " ";
        }
        System.out.println(sounds);
        while (last instanceof Dog) {
            last = last == dog ? cat : (Dog) dog;
        }
        System.out.println(last.sound() + (last == cat) + (last != dog));
        Object[] objects = pack;
        System.out.println((objects instanceof Animal[]) + " " + (objects instanceof Puppy[]));
        System.out.println(((Dog[]) objects)[1].sound() + ((Puppy) pack[1]).age);
        Exception error = yes ? new Refused("no", 1) : new Lost();
        RuntimeException refused = (RuntimeException) error;
        System.out.println(error.getMessage() + error + (refused instanceof Lost));
        switch (((Refused) refused).code) {
            case Refused.MANY - 1:
                System.out.println("one");
                break;
            default:
                System.out.println("many");
        }
        Dog wrong = (Dog) last;
        System.out.println(wrong);
    }
}

class Animal {
    String sound() {
        return "none ";
    }
}

class Dog extends Animal {
    String sound() {
        return "bark ";
    }
}

final class Puppy extends Dog {
    int age = 1;

    String sound() {
        return "small " + super.sound();
    }
}

class Cat extends Animal {
    String sound() {
        return "meow ";
    }
}

class Refused extends RuntimeException {
    static final int MANY = 2;
    final int code;

    Refused(String message, int code) {
        super(message);
        this.code = code;
    }

    public String getMessage() {
        return super.getMessage() + ":" + code;
    }
}

class Lost extends RuntimeException {}
